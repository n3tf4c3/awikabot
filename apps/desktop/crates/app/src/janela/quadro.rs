//! O quadro de tarefas na janela: a seção "Ambientes" da lateral e, no lugar da conversa, as
//! colunas do ambiente aberto, com o cartão de cada tarefa, a tarefa aberta, com a conversa e o
//! histórico dela, e a lista de arquivadas.
//!
//! O que o quadro guarda e as regras de quem vence entre a foto, o fluxo e as respostas ficam em
//! `awikabot_cliente::quadro`, sem GPUI; as regras dos formulários, em
//! `awikabot_cliente::formulario_tarefa`. Aqui estão a busca da foto, com a nova tentativa quando
//! ela falha, o lugar que o quadro ocupa na janela, os pedidos que os botões e os formulários
//! mandam ao servidor e o desenho.

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::aprovacoes::{Aprovacoes, Item, intercalar};
use awikabot_cliente::catalogo::rotulo_do_bot;
use awikabot_cliente::contrato::{
    Ambiente, AmbienteEdicao, AprovacaoEstado, ColunaDaTarefa, Esteira, Evento, ListaMensagens, ListaPassagens, ListaTarefas,
    PassagemDaTarefa, Tarefa, Template, limites,
};
use awikabot_cliente::conversa::{Conversa, Efeito};
use awikabot_cliente::cor_do_bot::cor_automatica;
use awikabot_cliente::formulario_tarefa::{
    CamposTarefa, CamposTemplate, ErrosTarefa, ErrosTemplate, PRIORIDADES, campos_da_tarefa, campos_do_template, edicao_da_tarefa,
    edicao_do_template, validar_ambiente, validar_tarefa, validar_template,
};
use awikabot_cliente::quadro::{
    Acao, EfeitoNoQuadro, Foto, SERVIDOR_ANTERIOR, Selo, Suporte, buscar_foto, dados_da_tarefa, linha_da_passagem, mensagem_da_recusa,
    rotulo_da_coluna, so_as_arquivadas, valor_da_coluna,
};
use awikabot_cliente::recarga::Carga;
use gpui::{App, Context, ElementId, Entity, FocusHandle, Focusable, SharedString, Subscription, div, prelude::*, px};

use super::{
    Janela, Leitura, SessaoAberta, Tela, acompanhar_o_fim, botao, campo_do_formulario, cor_de, e_o_cartao, ir_ao_fim, no_fim,
    posicao_na_conversa, rotulo_do_campo, texto_pequeno,
};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

/// O que a área central mostra quando não há formulário de bot nem tela "Motores" por cima.
pub(super) enum Lugar {
    /// A conversa do bot selecionado.
    Conversa,
    /// Numa caixa: com a tarefa aberta e a lista de arquivadas, é muito maior que a outra variante.
    Quadro(Box<QuadroAberto>),
}

/// O quadro de um ambiente, aberto no lugar da conversa. O bot selecionado e o rascunho dele não
/// mudam enquanto isso: voltar cai na mesma conversa. No lugar das colunas pode estar uma tarefa
/// aberta, e por cima das duas, a lista de arquivadas. Por cima de tudo, a tela de templates.
pub(super) struct QuadroAberto {
    pub(super) ambiente_id: String,
    /// A tarefa aberta pelo cartão dela, no lugar das colunas.
    tarefa: Option<TarefaAberta>,
    /// A lista de arquivadas, por cima da tarefa aberta e das colunas.
    arquivadas: Option<Arquivadas>,
    /// A tela de templates, por cima de tudo o que o quadro mostra. Mora aqui para sair junto com
    /// o quadro: quem vai a um bot ou a outro ambiente a deixa para trás.
    templates: Option<TelaDeTemplates>,
}

impl QuadroAberto {
    fn novo(ambiente_id: String) -> Self {
        Self { ambiente_id, tarefa: None, arquivadas: None, templates: None }
    }

    /// A tarefa cujo painel está na tela: a arquivada aberta pela lista ou, sem a lista por cima, a
    /// que foi aberta pelo cartão.
    fn tarefa_na_tela(&self) -> Option<&TarefaAberta> {
        match &self.arquivadas {
            Some(arquivadas) => arquivadas.aberta.as_ref(),
            None => self.tarefa.as_ref(),
        }
    }

    /// A tarefa aberta cujos cartões de aprovação têm botões: a aberta pelo cartão, sem a lista
    /// de arquivadas por cima. A arquivada não espera decisão nenhuma.
    pub(super) fn tarefa_com_botoes(&self) -> Option<&TarefaAberta> {
        if self.arquivadas.is_some() { None } else { self.tarefa.as_ref() }
    }

    /// A leitura da conversa da tarefa que está na tela.
    pub(super) fn leitura_na_tela(&mut self) -> Option<&mut Leitura> {
        let na_tela = match &mut self.arquivadas {
            Some(arquivadas) => arquivadas.aberta.as_mut(),
            None => self.tarefa.as_mut(),
        };
        na_tela.map(|tarefa| &mut tarefa.leitura)
    }

    /// As tarefas abertas: a do cartão, na tela ou por baixo da lista de arquivadas, e a arquivada.
    fn abertas(&mut self) -> impl Iterator<Item = &mut TarefaAberta> {
        self.tarefa.iter_mut().chain(self.arquivadas.iter_mut().filter_map(|arquivadas| arquivadas.aberta.as_mut()))
    }
}

/// Uma tarefa aberta: o painel dela, com a conversa e o histórico.
pub(super) struct TarefaAberta {
    /// Qual abertura é esta: a resposta do pedido de outra abertura não mexe nesta.
    abertura: u64,
    pub(super) tarefa_id: String,
    /// A tarefa arquivada, como veio na lista de arquivadas: o quadro só guarda as ativas, e é
    /// dele que vem a que foi aberta pelo cartão.
    arquivada: Option<Tarefa>,
    pub(super) conversa: Conversa,
    carga_da_conversa: Carga,
    /// O pedido da página anterior da conversa já saiu e ainda não voltou.
    carregando_anteriores: bool,
    leitura: Leitura,
    /// O histórico: as passagens da tarefa de uma coluna a outra, na ordem em que aconteceram.
    passagens: Vec<PassagemDaTarefa>,
    carga_do_historico: Carga,
    /// O último pedido do histórico que saiu: só a resposta dele vale.
    pedido_do_historico: u64,
    /// O pedido de aprovação que trouxe a pessoa até aqui, pelo aviso do sistema ou pela conversa
    /// do bot: a página que chegar rola até o cartão dele.
    mostrar_pedido: Option<String>,
}

impl TarefaAberta {
    fn nova(abertura: u64, tarefa_id: &str, arquivada: Option<Tarefa>) -> Self {
        Self {
            abertura,
            tarefa_id: tarefa_id.to_owned(),
            arquivada,
            conversa: Conversa::default(),
            carga_da_conversa: Carga::Carregando,
            carregando_anteriores: false,
            leitura: Leitura::nova(),
            passagens: Vec::new(),
            carga_do_historico: Carga::Carregando,
            pedido_do_historico: 0,
            mostrar_pedido: None,
        }
    }

    /// Traz o cartão de um pedido para a tela. Devolve `false` se a conversa não tem esse cartão.
    pub(super) fn rolar_ate_o_pedido(&self, aprovacoes: &Aprovacoes, aprovacao_id: &str) -> bool {
        let da_tarefa = aprovacoes.da_tarefa(&self.tarefa_id);
        let posicao = posicao_na_conversa(&self.conversa, &da_tarefa, FILHOS_ANTES_DA_CONVERSA, |item| e_o_cartao(item, aprovacao_id));
        if let Some(posicao) = posicao {
            self.leitura.rolagem.scroll_to_item(posicao);
        }
        posicao.is_some()
    }
}

/// A lista de arquivadas do ambiente aberto: só de leitura, buscada a cada abertura. O fluxo de
/// eventos não a mantém.
struct Arquivadas {
    /// Qual abertura é esta: a lista pedida por outra abertura não entra nesta.
    abertura: u64,
    carga: Carga,
    tarefas: Vec<Tarefa>,
    /// A frase da busca que não deu certo.
    aviso: Option<SharedString>,
    /// A arquivada aberta, por cima da lista.
    aberta: Option<TarefaAberta>,
}

/// O pedido de buscar uma tarefa que o app não conhece, para abri-la.
struct IdaATarefa {
    credencial: Credencial,
    /// A pessoa pode ir a outro lugar enquanto a tarefa é buscada: a resposta só a leva à tarefa
    /// se nada mudou de lugar no meio.
    abertura: u64,
    tarefa_id: String,
    /// O pedido de aprovação cujo cartão deve vir para a tela.
    aprovacao_id: Option<String>,
    /// Sem a tarefa, a pessoa vai à conversa do bot que a roda.
    bot_id: String,
    revisao: u64,
}

/// Na lista de mensagens da tarefa aberta, o bloco da descrição e do histórico vem antes da conversa.
const FILHOS_ANTES_DA_CONVERSA: usize = 1;

pub(super) const AVISO_DE_AMBIENTE_APAGADO: &str = "O ambiente foi apagado em outro aparelho.";
const AVISO_DE_TAREFA_ARQUIVADA: &str = "A tarefa foi arquivada em outro aparelho.";

/// O formulário de ambiente ou o de tarefa, na área central, no lugar da conversa ou das colunas.
/// O formulário de bot e a tela "Motores" abrem por cima dele, e fechá-los volta a ele.
pub(super) struct FormularioDoQuadro {
    /// Qual abertura é esta: a resposta do pedido de um formulário que já fechou não mexe neste.
    abertura: u64,
    qual: Qual,
}

enum Qual {
    Ambiente(FormularioDeAmbiente),
    /// Bem maior que o de ambiente: fica fora do enum.
    Tarefa(Box<FormularioDeTarefa>),
}

/// O pedido do formulário de ambiente que saiu e ainda não voltou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PedidoDoAmbiente {
    Salvar,
    Apagar,
}

struct FormularioDeAmbiente {
    /// O ambiente em edição; `None` quando é um ambiente novo.
    ambiente: Option<Ambiente>,
    nome: Entity<CampoDeTexto>,
    /// A pessoa já tentou salvar: daí em diante o aviso do campo acompanha o que está nele.
    tentou: bool,
    pedido: Option<PedidoDoAmbiente>,
    /// Enter no nome salva.
    _confirmado: Subscription,
}

struct FormularioDeTarefa {
    ambiente_id: String,
    /// A tarefa em edição, como estava quando o formulário abriu; `None` quando é uma tarefa nova.
    tarefa: Option<Tarefa>,
    titulo: Entity<CampoDeTexto>,
    descricao: Entity<CampoDeTexto>,
    /// Escolhido na lista; vazio enquanto não há bot nenhum, e assim o formulário não salva.
    bot_id: String,
    /// Escolhido na lista; `None` é o "Sem template".
    template_id: Option<String>,
    prioridade: i64,
    /// A pessoa já tentou salvar: daí em diante o aviso de cada campo acompanha o que está nele.
    tentou: bool,
    ocupado: bool,
    /// Enter no título salva.
    _confirmado: Subscription,
}

impl FormularioDeTarefa {
    fn campos(&self, cx: &App) -> CamposTarefa {
        CamposTarefa {
            titulo: self.titulo.read(cx).texto().to_owned(),
            descricao: self.descricao.read(cx).texto().to_owned(),
            bot_id: self.bot_id.clone(),
            template_id: self.template_id.clone(),
            prioridade: self.prioridade,
        }
    }

    /// O bot de uma tarefa que já rodou não muda: a conversa dela é dele.
    fn bot_travado(&self) -> bool {
        self.tarefa.as_ref().is_some_and(|tarefa| tarefa.tentativas > 0)
    }

    /// O aviso de cada campo. Antes da primeira tentativa de salvar não há nenhum; depois dela, é
    /// o do que está no campo agora: sai quando o campo volta a valer e volta se ele errar de novo.
    fn erros(&self, cx: &App) -> ErrosTarefa {
        if !self.tentou {
            return ErrosTarefa::default();
        }
        validar_tarefa(&self.campos(cx)).err().unwrap_or_default()
    }
}

impl FormularioDeAmbiente {
    /// O aviso do nome, pela mesma regra do formulário de tarefa.
    fn erro(&self, cx: &App) -> Option<String> {
        if !self.tentou {
            return None;
        }
        validar_ambiente(self.nome.read(cx).texto()).err()
    }
}

impl FormularioDoQuadro {
    /// Os campos de texto, na ordem em que o Tab passa por eles.
    pub(super) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        match &self.qual {
            Qual::Ambiente(formulario) => vec![&formulario.nome],
            Qual::Tarefa(formulario) => vec![&formulario.titulo, &formulario.descricao],
        }
    }

    /// O ambiente de que o formulário depende: o que ele renomeia, ou o da tarefa. Sem esse
    /// ambiente, o formulário não tem o que salvar.
    fn ambiente_id(&self) -> Option<&str> {
        match &self.qual {
            Qual::Ambiente(formulario) => formulario.ambiente.as_ref().map(|ambiente| ambiente.id.as_str()),
            Qual::Tarefa(formulario) => Some(&formulario.ambiente_id),
        }
    }

    /// O pedido de apagar este ambiente saiu deste formulário e ainda não voltou.
    fn apagando(&self, ambiente_id: &str) -> bool {
        matches!(&self.qual, Qual::Ambiente(formulario) if formulario.pedido == Some(PedidoDoAmbiente::Apagar))
            && self.ambiente_id() == Some(ambiente_id)
    }
}

/// A tela de templates: a lista deles e, no lugar dela, o formulário de um. Fica por cima de tudo o
/// que o quadro mostra, tarefa aberta e lista de arquivadas inclusive.
pub(super) struct TelaDeTemplates {
    formulario: Option<FormularioDeTemplate>,
}

impl TelaDeTemplates {
    /// Os campos de texto, na ordem em que o Tab passa por eles: os do formulário, se há um aberto.
    pub(super) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        self.formulario.iter().flat_map(|formulario| [&formulario.nome, &formulario.instrucoes]).collect()
    }
}

/// O pedido do formulário de template que saiu e ainda não voltou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PedidoDoTemplate {
    Salvar,
    Apagar,
}

struct FormularioDeTemplate {
    /// Qual abertura é esta, tirada de `aberturas_de_tarefa`: a resposta do pedido de um formulário
    /// que já fechou não mexe neste, e a de uma tela que a pessoa deixou não a reabre.
    abertura: u64,
    /// O template em edição, como estava quando o formulário abriu; `None` quando é um template novo.
    template: Option<Template>,
    nome: Entity<CampoDeTexto>,
    instrucoes: Entity<CampoDeTexto>,
    /// A pessoa já tentou salvar: daí em diante o aviso de cada campo acompanha o que está nele.
    tentou: bool,
    pedido: Option<PedidoDoTemplate>,
    /// Enter no nome salva.
    _confirmado: Subscription,
}

impl FormularioDeTemplate {
    fn campos(&self, cx: &App) -> CamposTemplate {
        CamposTemplate { nome: self.nome.read(cx).texto().to_owned(), instrucoes: self.instrucoes.read(cx).texto().to_owned() }
    }

    /// O aviso de cada campo, pela mesma regra do formulário de tarefa: nenhum antes da primeira
    /// tentativa de salvar, e depois dela, o do que está no campo agora.
    fn erros(&self, cx: &App) -> ErrosTemplate {
        if !self.tentou {
            return ErrosTemplate::default();
        }
        validar_template(&self.campos(cx)).err().unwrap_or_default()
    }
}

/// O que o pedido do formulário de template leva de volta: de qual formulário saiu, para a resposta
/// não mexer em outro, e a revisão do template lida antes de ele sair.
struct PedidoDeTemplate {
    credencial: Credencial,
    abertura: u64,
    revisao: u64,
}

/// De onde saiu um pedido sobre uma tarefa, e a revisão dela lida antes de ele sair.
struct PedidoDeTarefa {
    credencial: Credencial,
    tarefa_id: String,
    /// O ambiente da tarefa: a frase de uma recusa só aparece no quadro dele.
    ambiente_id: String,
    revisao: u64,
}

/// Cada coluna encolhe até aqui; passando disso, a faixa das colunas rola para o lado.
const LARGURA_MINIMA_DA_COLUNA: f32 = 132.;
/// Quantos ambientes a lateral mostra antes de a lista deles rolar.
const AMBIENTES_A_VISTA: f32 = 5.;
/// O espaço acima e abaixo do nome, numa linha de ambiente da lateral.
const RESPIRO_DA_LINHA: f32 = 6.;

impl SessaoAberta {
    /// O ambiente cujo quadro está aberto.
    pub(super) fn ambiente_aberto(&self) -> Option<&str> {
        match &self.lugar {
            Lugar::Quadro(aberto) => Some(&aberto.ambiente_id),
            Lugar::Conversa => None,
        }
    }

    /// Tira a tela de templates da frente, com o formulário que ela tiver, e a pessoa deixa de ser
    /// levada à tarefa que ainda estava sendo buscada. Devolve `true` se ela estava aberta.
    pub(super) fn sair_da_tela_de_templates(&mut self) -> bool {
        let Lugar::Quadro(aberto) = &mut self.lugar else { return false };
        if aberto.templates.take().is_none() {
            return false;
        }
        self.aberturas_de_tarefa += 1;
        self.aviso_do_quadro = None;
        true
    }

    /// A tela de templates, quando aberta no quadro.
    pub(super) fn tela_de_templates(&self) -> Option<&TelaDeTemplates> {
        match &self.lugar {
            Lugar::Quadro(aberto) => aberto.templates.as_ref(),
            Lugar::Conversa => None,
        }
    }

    /// Há uma tela, ou um formulário, por cima do que escolhe os cartões de aprovação com botões e
    /// da leitura da tarefa aberta: a tela "Motores", o formulário de bot, o do quadro ou a tela de
    /// templates. O que está por baixo não está na tela, e ninguém decide o que não vê.
    pub(super) fn com_algo_por_cima(&self) -> bool {
        self.formulario.is_some() || self.motores.is_some() || self.formulario_do_quadro.is_some() || self.tela_de_templates().is_some()
    }

    /// Para onde o teclado vai quando o que estava por cima fecha: o primeiro campo do formulário
    /// de template ou do quadro, se há um aberto; senão o campo de mensagem, na conversa, ou a
    /// própria janela, no quadro, que não tem campo.
    pub(super) fn foco_do_lugar(&self, da_janela: &FocusHandle, cx: &App) -> FocusHandle {
        let da_tela = self.tela_de_templates().and_then(|templates| templates.campos().first().copied());
        let do_formulario = self.formulario_do_quadro.as_ref().and_then(|formulario| formulario.campos().first().copied());
        if let Some(campo) = da_tela.or(do_formulario) {
            return campo.focus_handle(cx);
        }
        match self.lugar {
            Lugar::Conversa => self.compositor.focus_handle(cx),
            Lugar::Quadro(_) => da_janela.clone(),
        }
    }
}

fn cor_do_selo(selo: &Selo) -> gpui::Rgba {
    match selo {
        Selo::EsperaAprovacao => tema::estado_de_aviso(),
        Selo::Rodando => tema::texto_secundario(),
        // As mesmas cores da resposta que falhou e da que foi interrompida, na conversa.
        Selo::Desfecho(desfecho) if desfecho == "falhou" => tema::estado_de_erro(),
        Selo::Desfecho(_) => tema::estado_de_aviso(),
    }
}

impl Janela {
    // --- A foto ---------------------------------------------------------------------------

    /// Busca a foto do quadro, numa rodada nova que desliga a tentativa marcada. Se a busca falha,
    /// tenta de novo sozinha, com espera crescente, até dar certo ou a sessão acabar.
    pub(super) fn carregar_quadro(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let rodada = sessao.recarga_do_quadro.pedir();
        sessao._espera_do_quadro = None;
        self.buscar_quadro(credencial, rodada, cx);
    }

    /// Se um evento mudar o quadro durante a busca, a foto pode ser mais velha que ele: ela só
    /// acrescenta o que faltava, e a busca é refeita.
    fn buscar_quadro(&mut self, credencial: &Credencial, rodada: u64, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let revisao = sessao.quadro.revisao();
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| buscar_foto(&api, &do_pedido),
            move |janela, resposta, cx| janela.ao_buscar_quadro(&da_resposta, rodada, revisao, resposta, cx),
        );
    }

    fn ao_buscar_quadro(
        &mut self,
        credencial: &Credencial,
        rodada: u64,
        revisao: u64,
        resposta: Result<Foto, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let foto = match resposta {
            Ok(foto) => foto,
            // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<Foto>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(_) => {
                let Some(sessao) = self.sessao_de(credencial) else { return };
                // A falha de uma rodada que já não vale não marca tentativa nenhuma.
                let Some(espera) = sessao.recarga_do_quadro.ao_falhar(rodada) else { return };
                sessao.carga_do_quadro = Carga::Falhou;
                let da_espera = credencial.clone();
                sessao._espera_do_quadro = Some(cx.spawn(async move |janela, cx| {
                    cx.background_executor().timer(espera).await;
                    janela.update(cx, |janela, cx| janela.tentar_quadro_de_novo(&da_espera, rodada, cx)).ok();
                }));
                cx.notify();
                return;
            }
        };
        let Some(sessao) = self.sessao_de(credencial) else { return };
        sessao.carga_do_quadro = Carga::Pronta;
        let em_dia = sessao.quadro.aplicar_foto(foto, revisao);
        // A foto em dia toma o lugar de tudo: o ambiente do quadro aberto pode não estar mais nela.
        let sem_o_aberto = sessao
            .ambiente_aberto()
            .is_some_and(|ambiente_id| sessao.quadro.suporte() != Suporte::Sim || sessao.quadro.ambiente(ambiente_id).is_none());
        self.conferir_formulario_do_quadro(cx);
        if sem_o_aberto {
            self.voltar_a_conversa(Some(AVISO_DE_AMBIENTE_APAGADO.into()), cx);
        }
        self.conferir_tarefa_aberta(credencial, false, cx);
        cx.notify();
        if !em_dia {
            self.carregar_quadro(credencial, cx);
        }
    }

    /// "Buscar de novo": uma rodada nova, na hora, sem esperar a tentativa marcada.
    fn buscar_quadro_agora(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        self.carregar_quadro(&credencial, cx);
    }

    /// A tentativa marcada depois de uma falha. Só sai se a rodada dela ainda for a atual.
    fn tentar_quadro_de_novo(&mut self, credencial: &Credencial, rodada: u64, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if sessao.recarga_do_quadro.vale(rodada) {
            self.buscar_quadro(credencial, rodada, cx);
        }
    }

    // --- O lugar do quadro na janela ------------------------------------------------------

    /// O clique num ambiente da lateral: o quadro dele toma o lugar da conversa e fecha o que
    /// estava por cima, o formulário de bot, a tela "Motores" ou um formulário do quadro.
    fn abrir_quadro(&mut self, credencial: &Credencial, ambiente_id: String, cx: &mut Context<Self>) {
        if self.sessao_de(credencial).is_none() {
            return;
        }
        self.fechar_formulario(cx);
        self.fechar_motores(cx);
        self.fechar_formulario_do_quadro(cx);
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.quadro.ambiente(&ambiente_id).is_none() {
            return;
        }
        // O quadro abre nas colunas, e quem foi a ele não é levado depois a uma tarefa que ainda
        // estava sendo buscada.
        sessao.aberturas_de_tarefa += 1;
        sessao.lugar = Lugar::Quadro(Box::new(QuadroAberto::novo(ambiente_id)));
        // A frase de uma recusa é do quadro em que ela aconteceu.
        sessao.aviso_do_quadro = None;
        // O campo de mensagem sai da tela, e o quadro não tem campo: o teclado fica na janela.
        self.foco_pendente = Some(self.foco.clone());
        cx.notify();
    }

    /// Sai do quadro para a conversa do bot selecionado, que ficou como estava. Com um formulário
    /// ou a tela "Motores" por cima, o teclado continua neles.
    pub(super) fn voltar_a_conversa(&mut self, aviso: Option<SharedString>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if matches!(sessao.lugar, Lugar::Conversa) {
            return;
        }
        sessao.lugar = Lugar::Conversa;
        sessao.aviso_do_quadro = None;
        if aviso.is_some() {
            sessao.aviso = aviso;
        }
        if sessao.formulario.is_none() && sessao.motores.is_none() && sessao.formulario_do_quadro.is_none() {
            self.foco_pendente = Some(sessao.compositor.focus_handle(cx));
        }
        cx.notify();
    }

    /// O fluxo disse que um ambiente foi apagado: quem estava no quadro dele volta à conversa,
    /// sabendo por quê, e o formulário que dependia dele fecha.
    pub(super) fn ao_apagar_ambiente(&mut self, ambiente_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        // O evento do "Apagar ambiente" deste app pode chegar antes da resposta do pedido: quem
        // apagou foi a própria pessoa, e não há o que avisar.
        let daqui = sessao.formulario_do_quadro.as_ref().is_some_and(|formulario| formulario.apagando(ambiente_id));
        self.sair_do_ambiente(ambiente_id, (!daqui).then(|| AVISO_DE_AMBIENTE_APAGADO.into()), cx);
    }

    /// O ambiente deixou de existir: o formulário que dependia dele fecha, e quem estava no quadro
    /// dele volta à conversa.
    fn sair_do_ambiente(&mut self, ambiente_id: &str, aviso: Option<SharedString>, cx: &mut Context<Self>) {
        let aberto = matches!(&self.tela, Tela::Sessao(sessao) if sessao.ambiente_aberto() == Some(ambiente_id));
        self.conferir_formulario_do_quadro(cx);
        if aberto {
            self.voltar_a_conversa(aviso, cx);
        }
    }

    // --- Os botões do cartão e da faixa ---------------------------------------------------

    /// O que um botão de tarefa faz. O do cartão manda a primeira ação da coluna; as outras são
    /// dos botões da tarefa aberta. Um pedido por tarefa de cada vez: com um a caminho, ou com a
    /// tarefa já fora da coluna do botão, nada sai.
    pub(super) fn agir_na_tarefa(&mut self, tarefa_id: &str, acao: Acao, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(tarefa) = sessao.quadro.tarefa(tarefa_id) else { return };
        if sessao.quadro.em_curso(tarefa_id) || !sessao.quadro.acoes(tarefa).contains(&acao) {
            return;
        }
        match acao {
            Acao::Editar => self.abrir_formulario_de_tarefa(Some(tarefa_id), cx),
            Acao::Parar => {
                // O servidor já aceitou parar: falta a tarefa sair de Rodando.
                if !sessao.quadro.parando(tarefa_id) {
                    self.pedir_na_tarefa(tarefa_id, |api, credencial, id| api.parar_tarefa(credencial, id), Self::ao_parar_tarefa, cx);
                }
            }
            Acao::Arquivar => {
                self.pedir_na_tarefa(tarefa_id, |api, credencial, id| api.arquivar_tarefa(credencial, id), Self::ao_mudar_tarefa, cx);
            }
            Acao::PorNaFila | Acao::TirarDaFila | Acao::MandarDeNovo | Acao::VoltarAoBacklog => {
                let Some(para) = acao.movimento() else { return };
                self.pedir_na_tarefa(
                    tarefa_id,
                    move |api, credencial, id| api.mover_tarefa(credencial, id, para),
                    Self::ao_mudar_tarefa,
                    cx,
                );
            }
        }
    }

    /// Manda um pedido sobre a tarefa, com a revisão dela lida antes, e marca que ele está a caminho.
    fn pedir_na_tarefa<R: Send + 'static>(
        &mut self,
        tarefa_id: &str,
        pedir: impl FnOnce(&Api, &Credencial, &str) -> Result<R, ErroApi> + Send + 'static,
        depois: fn(&mut Self, &PedidoDeTarefa, Result<R, ErroApi>, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(ambiente_id) = sessao.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.ambiente_id.clone()) else { return };
        if !sessao.quadro.comecar(tarefa_id) {
            return;
        }
        sessao.aviso_do_quadro = None;
        let pedido = PedidoDeTarefa {
            credencial: sessao.credencial.clone(),
            tarefa_id: tarefa_id.to_owned(),
            ambiente_id,
            revisao: sessao.quadro.revisao_da_tarefa(tarefa_id),
        };
        let (credencial, do_pedido) = (pedido.credencial.clone(), pedido.tarefa_id.clone());
        self.em_segundo_plano(
            cx,
            move |api| pedir(&api, &credencial, &do_pedido),
            move |janela, resposta, cx| depois(janela, &pedido, resposta, cx),
        );
        cx.notify();
    }

    /// A resposta de mover ou de arquivar: a tarefa como ficou, se o fluxo não a mudou no meio.
    fn ao_mudar_tarefa(&mut self, pedido: &PedidoDeTarefa, resposta: Result<Tarefa, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        sessao.quadro.terminar(&pedido.tarefa_id);
        match resposta {
            Ok(tarefa) => {
                let aceita = sessao.quadro.aplicar_resposta_da_tarefa(tarefa, pedido.revisao);
                cx.notify();
                // A coluna mudou pela resposta: o evento que disser o mesmo depois já não é uma
                // mudança de coluna, e não traria o histórico da tarefa aberta.
                if aceita {
                    self.conferir_tarefa_aberta(&pedido.credencial, true, cx);
                    self.buscar_historico_da_tarefa_aberta(&pedido.credencial, &pedido.tarefa_id, cx);
                }
            }
            Err(erro) => self.recusa_no_quadro(&pedido.credencial, Some(&pedido.ambiente_id), &erro, cx),
        }
    }

    /// A resposta de parar. O aceite não traz a tarefa: ela chega pelo fluxo, fora de Rodando.
    fn ao_parar_tarefa(&mut self, pedido: &PedidoDeTarefa, resposta: Result<(), ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        sessao.quadro.terminar(&pedido.tarefa_id);
        match resposta {
            Ok(()) => {
                sessao.quadro.marcar_parando(&pedido.tarefa_id);
                cx.notify();
            }
            // A tarefa terminou sozinha antes de o pedido chegar: não há o que avisar.
            Err(ErroApi::Servidor { codigo, .. }) if codigo == "sem_turno_ativo" => cx.notify(),
            Err(erro) => self.recusa_no_quadro(&pedido.credencial, Some(&pedido.ambiente_id), &erro, cx),
        }
    }

    /// Um pedido do quadro não deu certo. A recusa do token segue o caminho de todos os pedidos e
    /// desfaz o pareamento; as outras viram frase no aviso do quadro, se a pessoa ainda está no
    /// quadro em que pediu (`ambiente_id`; `None` vale para qualquer quadro).
    fn recusa_no_quadro(&mut self, credencial: &Credencial, ambiente_id: Option<&str>, erro: &ErroApi, cx: &mut Context<Self>) {
        if matches!(erro, ErroApi::NaoAutenticado) {
            self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let aberto = sessao.ambiente_aberto();
        if aberto.is_some() && ambiente_id.is_none_or(|ambiente_id| aberto == Some(ambiente_id)) {
            sessao.aviso_do_quadro = Some(mensagem_da_recusa(erro).into());
        }
        cx.notify();
    }

    /// "Retomar", na faixa da fila parada. A resposta só vale se o fluxo não disse outra coisa no meio.
    fn retomar_esteira(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.retomando {
            return;
        }
        sessao.retomando = true;
        sessao.aviso_do_quadro = None;
        let revisao = sessao.quadro.revisao_da_esteira();
        let (do_pedido, da_resposta) = (sessao.credencial.clone(), sessao.credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.retomar_esteira(&do_pedido),
            move |janela, resposta, cx| janela.ao_retomar_esteira(&da_resposta, revisao, resposta, cx),
        );
        cx.notify();
    }

    fn ao_retomar_esteira(&mut self, credencial: &Credencial, revisao: u64, resposta: Result<Esteira, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        sessao.retomando = false;
        match resposta {
            Ok(esteira) => {
                sessao.quadro.aplicar_resposta_da_esteira(&esteira, revisao);
                cx.notify();
            }
            Err(erro) => self.recusa_no_quadro(credencial, None, &erro, cx),
        }
    }

    // --- Os formulários do quadro ---------------------------------------------------------

    /// Põe um formulário do quadro na área central, com o teclado no primeiro campo. O formulário
    /// de bot e a tela "Motores" saem da frente dele.
    fn por_formulario_do_quadro(&mut self, qual: Qual, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        sessao.formulario = None;
        sessao.motores = None;
        // Ele ficaria por baixo da tela de templates, que está por cima de tudo: quem o abriu quer vê-lo.
        sessao.sair_da_tela_de_templates();
        sessao.aberturas_do_quadro += 1;
        let formulario = FormularioDoQuadro { abertura: sessao.aberturas_do_quadro, qual };
        self.foco_pendente = formulario.campos().first().map(|campo| campo.focus_handle(cx));
        sessao.formulario_do_quadro = Some(formulario);
        sessao.aviso_do_quadro = None;
        cx.notify();
    }

    /// Fecha o formulário do quadro, sem salvar. O pedido que ele já mandou segue, e a resposta
    /// vale para o quadro.
    pub(super) fn fechar_formulario_do_quadro(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.formulario_do_quadro.take().is_none() {
            return;
        }
        sessao.aviso_do_quadro = None;
        if sessao.formulario.is_none() && sessao.motores.is_none() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
        }
        cx.notify();
    }

    /// O quadro mudou, pela foto ou pelo fluxo. O formulário cujo ambiente não existe mais fecha;
    /// no de tarefa, o template apagado some da lista, e a escolha que era ele volta a "Sem template";
    /// o formulário de template cujo template sumiu também fecha.
    pub(super) fn conferir_formulario_do_quadro(&mut self, cx: &mut Context<Self>) {
        self.conferir_formulario_de_template(cx);
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario_do_quadro else { return };
        if formulario.ambiente_id().is_some_and(|ambiente_id| sessao.quadro.ambiente(ambiente_id).is_none()) {
            self.fechar_formulario_do_quadro(cx);
            return;
        }
        if let Qual::Tarefa(da_tarefa) = &mut formulario.qual
            && da_tarefa.template_id.as_deref().is_some_and(|template_id| sessao.quadro.template(template_id).is_none())
        {
            da_tarefa.template_id = None;
            cx.notify();
        }
    }

    /// O formulário do quadro desta sessão, se ainda for o da abertura que fez o pedido.
    fn formulario_do_quadro_de(&mut self, credencial: &Credencial, abertura: u64) -> Option<&mut FormularioDoQuadro> {
        self.sessao_de(credencial)?.formulario_do_quadro.as_mut().filter(|formulario| formulario.abertura == abertura)
    }

    /// O pedido de um formulário do quadro não deu certo: a frase fica nele, com o que a pessoa
    /// digitou. Se ele já fechou, não há a quem dizer.
    fn recusa_no_formulario_do_quadro(&mut self, credencial: &Credencial, abertura: u64, erro: &ErroApi, cx: &mut Context<Self>) {
        if matches!(erro, ErroApi::NaoAutenticado) {
            self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(formulario) = self.formulario_do_quadro_de(credencial, abertura) else { return };
        match &mut formulario.qual {
            Qual::Ambiente(do_ambiente) => do_ambiente.pedido = None,
            Qual::Tarefa(da_tarefa) => da_tarefa.ocupado = false,
        }
        if let Some(sessao) = self.sessao_de(credencial) {
            sessao.aviso_do_quadro = Some(mensagem_da_recusa(erro).into());
        }
        cx.notify();
    }

    /// Abre o formulário de ambiente: vazio para um novo, ou com o nome do que vai ser renomeado.
    fn abrir_formulario_de_ambiente(&mut self, ambiente_id: Option<&str>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        // Num servidor sem o quadro, ou enquanto não se sabe, não há onde criar.
        if sessao.quadro.suporte() != Suporte::Sim {
            return;
        }
        let ambiente = match ambiente_id {
            Some(ambiente_id) => {
                let Some(ambiente) = sessao.quadro.ambiente(ambiente_id) else { return };
                Some(ambiente.clone())
            }
            None => None,
        };
        let nome = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Como o ambiente aparece na lista", limites::NOME_AMBIENTE, cx);
            if let Some(ambiente) = &ambiente {
                campo.definir(&ambiente.nome, cx);
            }
            campo
        });
        let confirmado = cx.subscribe(&nome, |janela: &mut Self, _, _: &Confirmado, cx| janela.salvar_ambiente(cx));
        let formulario = FormularioDeAmbiente { ambiente, nome, tentou: false, pedido: None, _confirmado: confirmado };
        self.por_formulario_do_quadro(Qual::Ambiente(formulario), cx);
    }

    /// "Renomear", no cabeçalho do quadro: o formulário do ambiente aberto.
    fn renomear_ambiente_aberto(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(ambiente_id) = sessao.ambiente_aberto().map(str::to_owned) else { return };
        self.abrir_formulario_de_ambiente(Some(&ambiente_id), cx);
    }

    fn salvar_ambiente(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(FormularioDoQuadro { abertura, qual: Qual::Ambiente(formulario) }) = &mut sessao.formulario_do_quadro else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.tentou = true;
        sessao.aviso_do_quadro = None;
        let Ok(entrada) = validar_ambiente(formulario.nome.read(cx).texto()) else {
            self.foco_pendente = Some(formulario.nome.focus_handle(cx));
            cx.notify();
            return;
        };
        let abertura = *abertura;
        let (do_pedido, da_resposta) = (sessao.credencial.clone(), sessao.credencial.clone());
        match &formulario.ambiente {
            None => {
                formulario.pedido = Some(PedidoDoAmbiente::Salvar);
                self.em_segundo_plano(
                    cx,
                    move |api| api.criar_ambiente(&do_pedido, &entrada),
                    move |janela, resposta, cx| janela.ao_salvar_ambiente(&da_resposta, abertura, None, resposta, cx),
                );
            }
            // Nada mudou: salvar é só fechar.
            Some(ambiente) if ambiente.nome == entrada.nome => self.fechar_formulario_do_quadro(cx),
            Some(ambiente) => {
                let (ambiente_id, revisao) = (ambiente.id.clone(), sessao.quadro.revisao_do_ambiente(&ambiente.id));
                formulario.pedido = Some(PedidoDoAmbiente::Salvar);
                let edicao = AmbienteEdicao { nome: entrada.nome };
                self.em_segundo_plano(
                    cx,
                    move |api| api.renomear_ambiente(&do_pedido, &ambiente_id, &edicao),
                    move |janela, resposta, cx| janela.ao_salvar_ambiente(&da_resposta, abertura, Some(revisao), resposta, cx),
                );
            }
        }
        cx.notify();
    }

    /// A resposta de criar (`revisao` é `None`) ou de renomear um ambiente. O ambiente novo abre
    /// o quadro dele, para quem ainda está no formulário que o criou.
    fn ao_salvar_ambiente(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        revisao: Option<u64>,
        resposta: Result<Ambiente, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let ambiente = match resposta {
            Ok(ambiente) => ambiente,
            Err(erro) => return self.recusa_no_formulario_do_quadro(credencial, abertura, &erro, cx),
        };
        let ambiente_id = ambiente.id.clone();
        // O ambiente que o app ainda não conhecia tem a revisão 0; se o fluxo o trouxe antes da
        // resposta, vale o do fluxo.
        sessao.quadro.aplicar_resposta_do_ambiente(ambiente, revisao.unwrap_or(0));
        cx.notify();
        if self.formulario_do_quadro_de(credencial, abertura).is_none() {
            return;
        }
        self.fechar_formulario_do_quadro(cx);
        if revisao.is_none() {
            self.abrir_quadro(credencial, ambiente_id, cx);
        }
    }

    /// "Apagar ambiente", no formulário de renomear. Não pede confirmação: o servidor só apaga o
    /// ambiente sem tarefas, e não há o que perder.
    fn apagar_ambiente(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(FormularioDoQuadro { abertura, qual: Qual::Ambiente(formulario) }) = &mut sessao.formulario_do_quadro else { return };
        let Some(ambiente_id) = formulario.ambiente.as_ref().map(|ambiente| ambiente.id.clone()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.pedido = Some(PedidoDoAmbiente::Apagar);
        sessao.aviso_do_quadro = None;
        let abertura = *abertura;
        let (do_pedido, da_resposta, do_ambiente) = (sessao.credencial.clone(), sessao.credencial.clone(), ambiente_id.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.apagar_ambiente(&do_pedido, &do_ambiente),
            move |janela, resposta, cx| janela.depois_de_apagar_ambiente(&da_resposta, abertura, &ambiente_id, resposta, cx),
        );
        cx.notify();
    }

    fn depois_de_apagar_ambiente(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        ambiente_id: &str,
        resposta: Result<(), ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if let Err(erro) = resposta {
            return self.recusa_no_formulario_do_quadro(credencial, abertura, &erro, cx);
        }
        sessao.quadro.tirar_ambiente(ambiente_id);
        cx.notify();
        // Sem aviso: quem apagou foi a própria pessoa.
        self.sair_do_ambiente(ambiente_id, None, cx);
    }

    /// Abre o formulário de tarefa: o de uma tarefa nova no ambiente aberto, ou o de editar uma.
    fn abrir_formulario_de_tarefa(&mut self, tarefa_id: Option<&str>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let (ambiente_id, tarefa) = match tarefa_id {
            Some(tarefa_id) => {
                let Some(tarefa) = sessao.quadro.tarefa(tarefa_id) else { return };
                (tarefa.ambiente_id.clone(), Some(tarefa.clone()))
            }
            None => {
                let Some(ambiente_id) = sessao.ambiente_aberto() else { return };
                (ambiente_id.to_owned(), None)
            }
        };
        let campos = match &tarefa {
            Some(tarefa) => campos_da_tarefa(tarefa),
            // O bot padrão é o selecionado na lateral, ou o primeiro da lista. Sem bot nenhum o
            // campo fica vazio, e o formulário não salva.
            None => {
                let padrao = sessao.selecionado.clone().or_else(|| sessao.bots.first().map(|bot| bot.id.clone()));
                CamposTarefa { bot_id: padrao.unwrap_or_default(), ..CamposTarefa::default() }
            }
        };
        let credencial = sessao.credencial.clone();
        let titulo = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("O que o bot deve fazer", limites::TITULO_TAREFA, cx);
            campo.definir(&campos.titulo, cx);
            campo
        });
        // Na descrição, Enter quebra a linha: o que salva é o botão, ou Enter no título.
        let descricao = cx.new(|cx| {
            let mut campo = CampoDeTexto::area("O que ele precisa saber para fazer", limites::DESCRICAO_TAREFA, (4, 10), false, cx);
            campo.definir(&campos.descricao, cx);
            campo
        });
        let confirmado = cx.subscribe(&titulo, |janela: &mut Self, _, _: &Confirmado, cx| janela.salvar_tarefa(cx));
        let formulario = FormularioDeTarefa {
            ambiente_id,
            tarefa,
            titulo,
            descricao,
            bot_id: campos.bot_id,
            template_id: campos.template_id,
            prioridade: campos.prioridade,
            tentou: false,
            ocupado: false,
            _confirmado: confirmado,
        };
        self.por_formulario_do_quadro(Qual::Tarefa(Box::new(formulario)), cx);
        // A lista de bots diz o motor e o modelo de cada um pelos nomes do catálogo.
        self.carregar_catalogo(&credencial, cx);
    }

    fn formulario_de_tarefa(&mut self) -> Option<&mut FormularioDeTarefa> {
        let Tela::Sessao(sessao) = &mut self.tela else { return None };
        match &mut sessao.formulario_do_quadro.as_mut()?.qual {
            Qual::Tarefa(formulario) => Some(formulario),
            Qual::Ambiente(_) => None,
        }
    }

    fn escolher_bot_da_tarefa(&mut self, bot_id: &str, cx: &mut Context<Self>) {
        let Some(formulario) = self.formulario_de_tarefa() else { return };
        if formulario.bot_travado() {
            return;
        }
        formulario.bot_id = bot_id.to_owned();
        cx.notify();
    }

    fn escolher_template_da_tarefa(&mut self, template_id: Option<&str>, cx: &mut Context<Self>) {
        let Some(formulario) = self.formulario_de_tarefa() else { return };
        formulario.template_id = template_id.map(str::to_owned);
        cx.notify();
    }

    fn escolher_prioridade_da_tarefa(&mut self, prioridade: i64, cx: &mut Context<Self>) {
        let Some(formulario) = self.formulario_de_tarefa() else { return };
        formulario.prioridade = prioridade;
        cx.notify();
    }

    fn salvar_tarefa(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(FormularioDoQuadro { abertura, qual: Qual::Tarefa(formulario) }) = &mut sessao.formulario_do_quadro else { return };
        if formulario.ocupado {
            return;
        }
        formulario.tentou = true;
        sessao.aviso_do_quadro = None;
        let entrada = match validar_tarefa(&formulario.campos(cx)) {
            Ok(entrada) => entrada,
            Err(erros) => {
                // O teclado vai para o primeiro campo a corrigir; o que vem de lista não tem campo.
                let a_corrigir = if erros.titulo.is_some() {
                    Some(&formulario.titulo)
                } else if erros.descricao.is_some() {
                    Some(&formulario.descricao)
                } else {
                    None
                };
                if let Some(campo) = a_corrigir {
                    self.foco_pendente = Some(campo.focus_handle(cx));
                }
                cx.notify();
                return;
            }
        };
        let abertura = *abertura;
        let (do_pedido, da_resposta) = (sessao.credencial.clone(), sessao.credencial.clone());
        match &formulario.tarefa {
            None => {
                formulario.ocupado = true;
                let ambiente_id = formulario.ambiente_id.clone();
                self.em_segundo_plano(
                    cx,
                    move |api| api.criar_tarefa(&do_pedido, &ambiente_id, &entrada),
                    move |janela, resposta, cx| janela.ao_salvar_tarefa(&da_resposta, abertura, None, resposta, cx),
                );
            }
            Some(tarefa) => match edicao_da_tarefa(tarefa, &entrada) {
                // Nada mudou: salvar é só fechar.
                None => self.fechar_formulario_do_quadro(cx),
                Some(edicao) => {
                    let tarefa_id = tarefa.id.clone();
                    // Um pedido por tarefa de cada vez.
                    if !sessao.quadro.comecar(&tarefa_id) {
                        return;
                    }
                    formulario.ocupado = true;
                    let (do_id, revisao) = (tarefa_id.clone(), sessao.quadro.revisao_da_tarefa(&tarefa_id));
                    self.em_segundo_plano(
                        cx,
                        move |api| api.editar_tarefa(&do_pedido, &do_id, &edicao),
                        move |janela, resposta, cx| {
                            janela.ao_salvar_tarefa(&da_resposta, abertura, Some((tarefa_id, revisao)), resposta, cx)
                        },
                    );
                }
            },
        }
        cx.notify();
    }

    /// A resposta de criar ou de editar uma tarefa; `editada` é a tarefa editada e a revisão dela
    /// lida antes do pedido.
    fn ao_salvar_tarefa(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        editada: Option<(String, u64)>,
        resposta: Result<Tarefa, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if let Some((tarefa_id, _)) = &editada {
            sessao.quadro.terminar(tarefa_id);
        }
        let tarefa = match resposta {
            Ok(tarefa) => tarefa,
            Err(erro) => return self.recusa_no_formulario_do_quadro(credencial, abertura, &erro, cx),
        };
        // A tarefa que o app ainda não conhecia tem a revisão 0; se o fluxo a trouxe antes da
        // resposta, vale a do fluxo.
        sessao.quadro.aplicar_resposta_da_tarefa(tarefa, editada.map_or(0, |(_, revisao)| revisao));
        cx.notify();
        if self.formulario_do_quadro_de(credencial, abertura).is_some() {
            self.fechar_formulario_do_quadro(cx);
        }
    }

    // --- Desenho --------------------------------------------------------------------------

    /// A seção "Ambientes" da lateral, entre a lista de bots e o rodapé: uma linha por ambiente,
    /// com o estado curto dele. Até cinco ficam à vista; passando disso, a lista rola.
    pub(super) fn desenhar_ambientes(&self, sessao: &SessaoAberta, cx: &mut Context<Self>) -> gpui::Div {
        let quadro = &sessao.quadro;
        // Só onde o servidor tem o quadro: antes da foto não se sabe, e num servidor anterior não há onde criar.
        let novo = (quadro.suporte() == Suporte::Sim).then(|| {
            botao("novo-ambiente", "Novo ambiente", false)
                .flex_none()
                .debug_selector(|| "novo-ambiente".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario_de_ambiente(None, cx)))
        });
        let secao = div().flex_none().flex().flex_col().border_t_1().border_color(tema::divisoria()).child(
            div()
                .px_3()
                .pt_3()
                .pb_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(tema::texto_forte())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Ambientes"),
                )
                .children(novo),
        );
        // Num servidor anterior ao quadro não há o que listar nem o que buscar de novo.
        if quadro.suporte() == Suporte::ServidorAnterior {
            return secao.child(
                texto_pequeno(SERVIDOR_ANTERIOR, tema::texto_secundario())
                    .px_3()
                    .pb_2()
                    .debug_selector(|| "ambientes-servidor-anterior".into()),
            );
        }

        let aberto = sessao.ambiente_aberto();
        let linhas: Vec<_> = quadro
            .ambientes()
            .iter()
            .enumerate()
            .map(|(indice, ambiente)| {
                let escolhido = aberto == Some(ambiente.id.as_str());
                let (credencial, id) = (sessao.credencial.clone(), ambiente.id.clone());
                // Tarefa parada à espera da pessoa vem antes das contagens: é o que ela precisa saber.
                let resumo = quadro.resumo_do_ambiente(&ambiente.id, &sessao.aprovacoes);
                let cor = if resumo.espera_aprovacao { tema::estado_de_aviso() } else { tema::texto_secundario() };
                let estado = resumo.rotulo().map(|rotulo| texto_pequeno(rotulo, cor).flex_none());
                div()
                    .id(("ambiente", indice))
                    .debug_selector(move || format!("ambiente-{indice}"))
                    .px_3()
                    .py(px(RESPIRO_DA_LINHA))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(escolhido, |linha| linha.bg(tema::selecionado()).text_color(tema::texto_forte()))
                    .when(!escolhido, |linha| linha.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
                    .child(div().flex_1().min_w_0().truncate().child(ambiente.nome.clone()))
                    .children(estado)
                    .on_click(cx.listener(move |janela, _, _, cx| janela.abrir_quadro(&credencial, id.clone(), cx)))
            })
            .collect();
        let sem_ambiente = match sessao.carga_do_quadro {
            _ if !linhas.is_empty() => None,
            Carga::Carregando => Some("Buscando os ambientes…"),
            Carga::Pronta => Some("Nenhum ambiente ainda."),
            Carga::Falhou => None,
        };
        // A busca falhou e tenta de novo sozinha; enquanto isso, a pessoa sabe e pode pedir já.
        let falha = (sessao.carga_do_quadro == Carga::Falhou).then(|| {
            div()
                .px_3()
                .pb_2()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .child(
                    texto_pequeno("Não foi possível buscar os ambientes e as tarefas.", tema::estado_de_aviso())
                        .debug_selector(|| "ambientes-sem-lista".into()),
                )
                .child(
                    botao("buscar-quadro-de-novo", "Buscar de novo", false)
                        .debug_selector(|| "buscar-quadro-de-novo".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_quadro_agora(cx))),
                )
        });
        let altura_da_lista = AMBIENTES_A_VISTA * (tema::ALTURA_DA_LINHA + 2. * RESPIRO_DA_LINHA);
        secao
            .child(div().id("lista-de-ambientes").max_h(px(altura_da_lista)).overflow_y_scroll().pb_1().children(linhas))
            .children(sem_ambiente.map(|texto| texto_pequeno(texto, tema::texto_secundario()).px_3().pb_2()))
            .children(falha)
    }

    /// O quadro do ambiente aberto, no lugar da conversa: as colunas lado a lado, cada uma rolando
    /// por si, e a faixa que avisa da fila parada.
    pub(super) fn desenhar_quadro(
        &self,
        sessao: &SessaoAberta,
        aberto: &QuadroAberto,
        descendo: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let quadro = &sessao.quadro;
        let nome = quadro.ambiente(&aberto.ambiente_id).map(|ambiente| ambiente.nome.clone()).unwrap_or_default();
        // Abaixo do cabeçalho: a lista de arquivadas, com a arquivada aberta por cima dela; sem a
        // lista, a tarefa aberta; sem tarefa aberta, as colunas.
        // A tela de templates vem antes de tudo isso (D3): o que estava por baixo continua lá.
        let centro = match (&aberto.templates, &aberto.arquivadas, aberto.tarefa_na_tela()) {
            (Some(templates), _, _) => Self::desenhar_templates(sessao, templates, cx).into_any_element(),
            (None, _, Some(tarefa)) => self.desenhar_tarefa_aberta(sessao, tarefa, descendo, cx).into_any_element(),
            (None, Some(arquivadas), None) => Self::desenhar_arquivadas(sessao, arquivadas, cx).into_any_element(),
            (None, None, None) => {
                let colunas: Vec<_> = quadro
                    .colunas_na_tela(&aberto.ambiente_id)
                    .into_iter()
                    .map(|coluna| self.desenhar_coluna(sessao, &aberto.ambiente_id, coluna, cx))
                    .collect();
                div().id("colunas").flex_1().min_h_0().flex().gap_2().p_3().overflow_x_scroll().children(colunas).into_any_element()
            }
        };
        // Com a fila parada, nenhuma tarefa em Pronta começa. Enquanto não se sabe, não há faixa.
        let parada = (quadro.andando() == Some(false)).then(|| {
            div()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(tema::divisoria())
                .debug_selector(|| "esteira-parada".into())
                .child(div().flex_1().min_w_0().text_color(tema::estado_de_aviso()).child("A fila está parada."))
                .child(
                    botao("retomar-esteira", if sessao.retomando { "Retomando…" } else { "Retomar" }, false)
                        .flex_none()
                        .debug_selector(|| "retomar-esteira".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.retomar_esteira(cx))),
                )
        });
        // Sem largura mínima zero, um nome longo empurra o quadro para fora da janela.
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(nome),
                    )
                    .child(
                        botao("templates", "Templates", false)
                            .flex_none()
                            .debug_selector(|| "templates".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_templates(cx))),
                    )
                    .child(
                        botao("ver-arquivadas", "Arquivadas", false)
                            .flex_none()
                            .debug_selector(|| "ver-arquivadas".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_arquivadas(cx))),
                    )
                    .child(
                        botao("renomear-ambiente", "Renomear", false)
                            .flex_none()
                            .debug_selector(|| "renomear-ambiente".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.renomear_ambiente_aberto(cx))),
                    )
                    .child(
                        botao("nova-tarefa", "Nova tarefa", true)
                            .flex_none()
                            .debug_selector(|| "nova-tarefa".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario_de_tarefa(None, cx))),
                    ),
            )
            .children(Self::desenhar_aviso_do_quadro(sessao).map(|aviso| aviso.px_4().py_2().border_b_1().border_color(tema::divisoria())))
            .children(parada)
            .child(centro)
    }

    /// A frase do último pedido do quadro que não deu certo, no cabeçalho dele e nos formulários.
    fn desenhar_aviso_do_quadro(sessao: &SessaoAberta) -> Option<gpui::Div> {
        let texto = sessao.aviso_do_quadro.clone()?;
        Some(div().text_color(tema::estado_de_erro()).debug_selector(|| "aviso-do-quadro".into()).child(texto))
    }

    /// Uma coluna: o nome, a contagem e os cartões, na ordem de `Quadro::da_coluna`.
    fn desenhar_coluna(&self, sessao: &SessaoAberta, ambiente_id: &str, coluna: ColunaDaTarefa, cx: &mut Context<Self>) -> gpui::Div {
        let valor = valor_da_coluna(coluna);
        let tarefas = sessao.quadro.da_coluna(ambiente_id, coluna);
        let cartoes: Vec<_> =
            tarefas.iter().enumerate().map(|(indice, tarefa)| self.desenhar_cartao(sessao, tarefa, &valor, indice, cx)).collect();
        let (da_coluna, da_lista) = (format!("coluna-{valor}"), format!("cartoes-{valor}"));
        div()
            .debug_selector(move || da_coluna)
            .flex_1()
            .min_w(px(LARGURA_MINIMA_DA_COLUNA))
            .h_full()
            .flex()
            .flex_col()
            .rounded_md()
            .bg(tema::painel())
            .child(
                div()
                    .px_2()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(rotulo_da_coluna(coluna)),
                    )
                    .child(texto_pequeno(tarefas.len().to_string(), tema::texto_secundario()).flex_none()),
            )
            .child(
                div()
                    .id(SharedString::from(da_lista))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(cartoes),
            )
    }

    /// O botão do cartão: a primeira ação da coluna da tarefa. Com um pedido a caminho sobre ela,
    /// fica apagado e não responde; depois do aceite de parar, diz "Parando…" até ela sair de Rodando.
    fn desenhar_acao_do_cartao(
        sessao: &SessaoAberta,
        tarefa: &Tarefa,
        coluna: &str,
        indice: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let acao = sessao.quadro.acoes(tarefa).first().copied()?;
        let parando = acao == Acao::Parar && sessao.quadro.parando(&tarefa.id);
        let espera = parando || sessao.quadro.em_curso(&tarefa.id);
        let (do_botao, tarefa_id) = (format!("acao-{coluna}-{indice}"), tarefa.id.clone());
        // A coluna é estreita: o botão ocupa a largura do cartão, e o texto que não cabe é cortado.
        let botao = div()
            .id(("acao", indice))
            .debug_selector(move || do_botao)
            .w_full()
            .min_w_0()
            .h(px(26.))
            .px_1()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .bg(tema::painel())
            .border_1()
            .border_color(tema::borda_de_controle())
            .child(div().min_w_0().truncate().text_size(px(tema::TAMANHO_PEQUENO)).child(if parando {
                "Parando…"
            } else {
                acao.rotulo()
            }));
        // O clique no botão é só dele: não chega ao cartão, que abriria a tarefa.
        Some(if espera {
            botao.text_color(tema::texto_apagado()).on_click(|_, _, cx| cx.stop_propagation())
        } else {
            botao.cursor_pointer().hover(|estilo| estilo.bg(tema::sob_o_mouse())).on_click(cx.listener(move |janela, _, _, cx| {
                cx.stop_propagation();
                janela.agir_na_tarefa(&tarefa_id, acao, cx);
            }))
        })
    }

    /// O cartão de uma tarefa: o que `Quadro::cartao` diz dela, de cima para baixo, e o botão da
    /// coluna. O clique no cartão abre a tarefa.
    fn desenhar_cartao(
        &self,
        sessao: &SessaoAberta,
        tarefa: &Tarefa,
        coluna: &str,
        indice: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let nome_do_bot = sessao.bots.iter().find(|bot| bot.id == tarefa.bot_id).map(|bot| bot.nome.as_str());
        let cartao = sessao.quadro.cartao(tarefa, nome_do_bot, &sessao.aprovacoes);
        let (do_cartao, do_selo) = (format!("tarefa-{coluna}-{indice}"), format!("selo-{coluna}-{indice}"));
        let acao = Self::desenhar_acao_do_cartao(sessao, tarefa, coluna, indice, cx);
        let cor_da_prioridade = if cartao.prioridade_alta { tema::estado_de_aviso() } else { tema::texto_secundario() };
        let prioridade = cartao.prioridade.map(|rotulo| texto_pequeno(rotulo, cor_da_prioridade));
        let tentativa = cartao.tentativa.map(|texto| texto_pequeno(texto, tema::texto_secundario()));
        let detalhes = (prioridade.is_some() || tentativa.is_some())
            .then(|| div().flex().items_center().gap_2().children(prioridade).children(tentativa));
        let selo = cartao.selo.map(|selo| texto_pequeno(selo.rotulo().to_owned(), cor_do_selo(&selo)).debug_selector(move || do_selo));
        let tarefa_id = tarefa.id.clone();
        div()
            .id(("tarefa", indice))
            .debug_selector(move || do_cartao)
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::divisoria())
            .cursor_pointer()
            .hover(|estilo| estilo.border_color(tema::borda_de_controle()))
            .on_click(cx.listener(move |janela, _, _, cx| janela.abrir_tarefa(&tarefa_id, cx)))
            // O título quebra em até duas linhas; o que não cabe nelas termina em reticências.
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_color(tema::texto_forte())
                    .child(cartao.titulo),
            )
            .child(texto_pequeno(cartao.de_quem, tema::texto_secundario()).w_full().min_w_0().truncate())
            .children(detalhes)
            .children(selo)
            .children(acao)
    }

    // --- Desenho dos formulários ------------------------------------------------------------

    /// O formulário do quadro, na área central: o título, o corpo, que rola, e os botões.
    pub(super) fn desenhar_formulario_do_quadro(
        &self,
        sessao: &SessaoAberta,
        formulario: &FormularioDoQuadro,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let (titulo, corpo): (SharedString, gpui::Div) = match &formulario.qual {
            Qual::Ambiente(do_ambiente) => {
                let titulo = match &do_ambiente.ambiente {
                    Some(ambiente) => format!("Renomear {}", ambiente.nome).into(),
                    None => "Novo ambiente".into(),
                };
                (titulo, Self::desenhar_formulario_de_ambiente(sessao, do_ambiente, cx))
            }
            Qual::Tarefa(da_tarefa) => {
                let titulo = if da_tarefa.tarefa.is_some() { "Editar tarefa" } else { "Nova tarefa" };
                (titulo.into(), Self::desenhar_formulario_de_tarefa(sessao, da_tarefa, cx))
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .p_3()
                    .truncate()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .text_color(tema::texto_forte())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(titulo),
            )
            .child(
                div()
                    .id("formulario-do-quadro")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(corpo.w_full().max_w(px(560.)).flex().flex_col().gap_3()),
            )
    }

    fn desenhar_formulario_de_ambiente(sessao: &SessaoAberta, formulario: &FormularioDeAmbiente, cx: &mut Context<Self>) -> gpui::Div {
        let erro = formulario.erro(cx);
        let salvando = formulario.pedido == Some(PedidoDoAmbiente::Salvar);
        // Só o ambiente que existe pode ser apagado.
        let apagar = formulario.ambiente.as_ref().map(|_| {
            let rotulo = if formulario.pedido == Some(PedidoDoAmbiente::Apagar) { "Apagando…" } else { "Apagar ambiente" };
            botao("apagar-ambiente", rotulo, false)
                .debug_selector(|| "apagar-ambiente".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.apagar_ambiente(cx)))
        });
        let explicacao = match &formulario.ambiente {
            Some(_) => "Enter salva. Só um ambiente sem tarefas pode ser apagado.",
            None => "Enter salva. Cada ambiente tem o próprio quadro de tarefas.",
        };
        div()
            .child(campo_com_aviso("Nome", &formulario.nome, Some(explicacao), erro, "aviso-do-nome"))
            .children(Self::desenhar_aviso_do_quadro(sessao))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        botao("salvar-ambiente", if salvando { "Salvando…" } else { "Salvar" }, true)
                            .debug_selector(|| "salvar-ambiente".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.salvar_ambiente(cx))),
                    )
                    .child(
                        botao("cancelar-ambiente", "Cancelar", false)
                            .debug_selector(|| "cancelar-ambiente".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_formulario_do_quadro(cx))),
                    )
                    .children(apagar),
            )
    }

    fn desenhar_formulario_de_tarefa(sessao: &SessaoAberta, formulario: &FormularioDeTarefa, cx: &mut Context<Self>) -> gpui::Div {
        let erros = formulario.erros(cx);
        let aviso_da_lista =
            |erro: Option<String>, seletor: &'static str| erro.map(|erro| aviso_do_campo(erro).debug_selector(move || seletor.into()));
        let catalogo = sessao.catalogo.as_ref();

        let escolha_do_bot = if sessao.bots.is_empty() {
            div().text_color(tema::estado_de_aviso()).debug_selector(|| "tarefa-sem-bot".into()).child("Crie um bot primeiro.")
        } else if formulario.bot_travado() {
            let do_bot = sessao.bots.iter().find(|bot| bot.id == formulario.bot_id);
            let rotulo = do_bot.map_or_else(|| "bot desconhecido".to_owned(), |bot| rotulo_do_bot(catalogo, bot));
            div().text_color(tema::texto_forte()).debug_selector(|| "tarefa-bot-travado".into()).child(rotulo)
        } else {
            div().flex().flex_col().items_start().gap_2().children(sessao.bots.iter().enumerate().map(|(indice, bot)| {
                let bot_id = bot.id.clone();
                opcao_da_lista(
                    ("tarefa-bot", indice),
                    format!("tarefa-bot-{indice}"),
                    rotulo_do_bot(catalogo, bot),
                    bot.id == formulario.bot_id,
                )
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_bot_da_tarefa(&bot_id, cx)))
            }))
        };
        let explicacao_do_bot = if formulario.bot_travado() {
            "O bot de uma tarefa que já rodou não muda."
        } else {
            "Quem faz a tarefa. Depois da primeira tentativa, o bot não muda."
        };
        let bot = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Bot"))
            .child(escolha_do_bot)
            .child(texto_pequeno(explicacao_do_bot, tema::texto_apagado()))
            // Sem bot nenhum, a frase da lista já diz o que fazer.
            .children(aviso_da_lista(erros.bot.filter(|_| !sessao.bots.is_empty()), "aviso-do-bot"));

        // O primeiro item é o "Sem template"; os outros, os templates, na ordem do servidor.
        let sem_template = std::iter::once((None, "Sem template".to_owned()));
        let templates = sessao.quadro.templates().iter().map(|template| (Some(template.id.clone()), template.nome.clone()));
        let lista_de_templates =
            div().flex().flex_wrap().gap_2().children(sem_template.chain(templates).enumerate().map(|(indice, (template_id, nome))| {
                let marcado = template_id == formulario.template_id;
                opcao_da_lista(("tarefa-template", indice), format!("tarefa-template-{indice}"), nome, marcado)
                    .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_template_da_tarefa(template_id.as_deref(), cx)))
            }));
        let template = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Template"))
            .child(lista_de_templates)
            .child(texto_pequeno("As instruções do template vão junto com a tarefa.", tema::texto_apagado()))
            .children(aviso_da_lista(erros.template, "aviso-do-template"));

        let lista_de_prioridades = div().flex().flex_wrap().gap_2().children(PRIORIDADES.iter().map(|(valor, rotulo)| {
            let valor = *valor;
            // O valor do contrato vai de 0 a 3: cabe no índice do elemento.
            opcao_da_lista(
                ("tarefa-prioridade", usize::try_from(valor).unwrap_or_default()),
                format!("tarefa-prioridade-{valor}"),
                *rotulo,
                valor == formulario.prioridade,
            )
            .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_prioridade_da_tarefa(valor, cx)))
        }));
        let prioridade = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Prioridade"))
            .child(lista_de_prioridades)
            .child(texto_pequeno("Na fila, a prioridade maior roda primeiro.", tema::texto_apagado()))
            .children(aviso_da_lista(erros.prioridade, "aviso-da-prioridade"));

        div()
            .child(campo_com_aviso("Título", &formulario.titulo, None, erros.titulo, "aviso-do-titulo"))
            .child(campo_com_aviso(
                "Descrição",
                &formulario.descricao,
                Some("Enter quebra a linha. Para salvar, use o botão, ou Enter no título."),
                erros.descricao,
                "aviso-da-descricao",
            ))
            .child(bot)
            .child(template)
            .child(prioridade)
            .children(Self::desenhar_aviso_do_quadro(sessao))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        botao("salvar-tarefa", if formulario.ocupado { "Salvando…" } else { "Salvar" }, true)
                            .debug_selector(|| "salvar-tarefa".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.salvar_tarefa(cx))),
                    )
                    .child(
                        botao("cancelar-tarefa", "Cancelar", false)
                            .debug_selector(|| "cancelar-tarefa".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_formulario_do_quadro(cx))),
                    ),
            )
    }
}

/// A tarefa aberta desta abertura, na tela ou por baixo da lista de arquivadas. `None` se a pessoa
/// já a fechou, abriu outra, ou se o app pediu tudo de novo depois de perder eventos: a resposta
/// de um pedido só vale para a abertura que o fez.
fn tarefa_da_abertura<'a>(lugar: &'a mut Lugar, abertura: u64, tarefa_id: &str) -> Option<&'a mut TarefaAberta> {
    let Lugar::Quadro(aberto) = lugar else { return None };
    aberto.abertas().find(|aberta| aberta.abertura == abertura && aberta.tarefa_id == tarefa_id)
}

/// A tarefa de quem é o evento, quando ele mexe na conversa de uma tarefa: os eventos de turno
/// dela e os pedidos de aprovação feitos nela.
fn tarefa_do_evento(evento: &Evento) -> Option<&str> {
    match evento {
        Evento::TarefaTurnoIniciado { tarefa_id, .. }
        | Evento::TarefaTexto { tarefa_id, .. }
        | Evento::TarefaTurnoTerminado { tarefa_id, .. } => Some(tarefa_id),
        Evento::AprovacaoPedida { aprovacao } | Evento::AprovacaoResolvida { aprovacao } => aprovacao.tarefa_id.as_deref(),
        _ => None,
    }
}

/// O nome de teste do botão de cada ação, na tarefa aberta.
fn seletor_da_acao(acao: Acao) -> &'static str {
    match acao {
        Acao::PorNaFila => "tarefa-por-na-fila",
        Acao::TirarDaFila => "tarefa-tirar-da-fila",
        Acao::Parar => "tarefa-parar",
        Acao::MandarDeNovo => "tarefa-mandar-de-novo",
        Acao::VoltarAoBacklog => "tarefa-para-o-backlog",
        Acao::Editar => "tarefa-editar",
        Acao::Arquivar => "tarefa-arquivar",
    }
}

impl Janela {
    // --- A tarefa aberta ------------------------------------------------------------------

    /// O clique no cartão: o painel da tarefa toma o lugar das colunas, e a conversa e o histórico
    /// dela são buscados.
    fn abrir_tarefa(&mut self, tarefa_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if sessao.quadro.tarefa(tarefa_id).is_none_or(|tarefa| tarefa.ambiente_id != aberto.ambiente_id) {
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        aberto.arquivadas = None;
        aberto.tarefa = Some(TarefaAberta::nova(abertura, tarefa_id, None));
        sessao.aviso_do_quadro = None;
        let credencial = sessao.credencial.clone();
        cx.notify();
        self.buscar_tarefa_aberta(&credencial, abertura, tarefa_id, cx);
    }

    /// Busca a conversa e o histórico da tarefa que acabou de abrir.
    fn buscar_tarefa_aberta(&mut self, credencial: &Credencial, abertura: u64, tarefa_id: &str, cx: &mut Context<Self>) {
        self.carregar_mensagens_da_tarefa(credencial, abertura, tarefa_id, cx);
        self.carregar_passagens(credencial, abertura, tarefa_id, cx);
    }

    fn carregar_mensagens_da_tarefa(&mut self, credencial: &Credencial, abertura: u64, tarefa_id: &str, cx: &mut Context<Self>) {
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        let (do_caminho, da_tarefa) = (tarefa_id.to_owned(), tarefa_id.to_owned());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_mensagens_da_tarefa(&do_pedido, &do_caminho),
            move |janela, resposta, cx| janela.ao_receber_pagina_da_tarefa(&da_resposta, abertura, &da_tarefa, resposta, cx),
        );
    }

    /// A página mais recente da conversa da tarefa chegou. Vale só para a abertura que a pediu;
    /// daí em diante, as regras são as da conversa do bot: a página entra mensagem por mensagem,
    /// sem desfazer o que o fluxo já trouxe, e só leva ao fim quem acabou de abrir ou já estava lá.
    fn ao_receber_pagina_da_tarefa(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        tarefa_id: &str,
        resposta: Result<ListaMensagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        let pagina = match resposta {
            Ok(pagina) => pagina,
            // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(_) => {
                aberta.carga_da_conversa = Carga::Falhou;
                cx.notify();
                return;
            }
        };
        aberta.carga_da_conversa = Carga::Pronta;
        // Os pedidos já resolvidos da tarefa vêm com a página dela.
        sessao.aprovacoes.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
        let ultima_antes = aberta.conversa.mensagens.last().cloned();
        aberta.conversa.aplicar_pagina_recente(pagina.mensagens, pagina.tem_mais);
        // Quem veio por um pedido de aprovação vê o cartão dele; senão, a conversa abre no fim.
        let no_pedido =
            aberta.mostrar_pedido.take().is_some_and(|aprovacao_id| aberta.rolar_ate_o_pedido(&sessao.aprovacoes, &aprovacao_id));
        let acabou_de_abrir = std::mem::take(&mut aberta.leitura.abrir_no_fim);
        if no_pedido {
            // A rolagem já foi mandada ao cartão.
        } else if acabou_de_abrir {
            ir_ao_fim(&mut aberta.leitura);
        } else {
            let mudou_o_fim = aberta.conversa.mensagens.last() != ultima_antes.as_ref();
            acompanhar_o_fim(&mut aberta.leitura, mudou_o_fim);
        }
        cx.notify();
    }

    /// Busca a página anterior à mensagem mais antiga da conversa da tarefa que está na tela.
    fn carregar_anteriores_da_tarefa(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let na_tela = match &mut aberto.arquivadas {
            Some(arquivadas) => arquivadas.aberta.as_mut(),
            None => aberto.tarefa.as_mut(),
        };
        let Some(aberta) = na_tela else { return };
        let Some(antes) = aberta.conversa.cursor_das_anteriores() else { return };
        if aberta.carregando_anteriores {
            return;
        }
        aberta.carregando_anteriores = true;
        sessao.aviso_do_quadro = None;
        let (abertura, tarefa_id) = (aberta.abertura, aberta.tarefa_id.clone());
        let (do_pedido, da_resposta, do_caminho) = (sessao.credencial.clone(), sessao.credencial.clone(), tarefa_id.clone());
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.listar_mensagens_anteriores_da_tarefa(&do_pedido, &do_caminho, antes),
            move |janela, resposta, cx| janela.ao_receber_anteriores_da_tarefa(&da_resposta, abertura, &tarefa_id, antes, resposta, cx),
        );
    }

    /// A página anterior a `antes` chegou. O que o fluxo trouxe durante o pedido fica como está,
    /// e a leitura continua na mensagem em que a pessoa estava.
    fn ao_receber_anteriores_da_tarefa(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        tarefa_id: &str,
        antes: u64,
        resposta: Result<ListaMensagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        aberta.carregando_anteriores = false;
        cx.notify();
        let pagina = match resposta {
            Ok(pagina) => pagina,
            Err(erro) => {
                self.recusa_no_quadro(credencial, None, &erro, cx);
                return;
            }
        };
        sessao.aprovacoes.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
        let onde_estava = aberta.conversa.mensagens.first().map(|primeira| primeira.id.clone());
        let da_tarefa = sessao.aprovacoes.da_tarefa(tarefa_id);
        if aberta.conversa.aplicar_pagina_anterior(antes, pagina.mensagens, pagina.tem_mais)
            && let Some(mensagem_id) = onde_estava
            && let Some(posicao) = posicao_na_conversa(
                &aberta.conversa,
                &da_tarefa,
                FILHOS_ANTES_DA_CONVERSA,
                |item| matches!(item, Item::Mensagem(mensagem) if mensagem.id == mensagem_id),
            )
        {
            // As mensagens novas entram acima; a que estava no alto da lista continua no alto.
            aberta.leitura.rolagem.scroll_to_top_of_item(posicao);
        }
    }

    /// O botão de descer da tarefa aberta: leva a conversa dela ao fim.
    fn descer_na_tarefa(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if let Some(leitura) = aberto.leitura_na_tela() {
            ir_ao_fim(leitura);
            cx.notify();
        }
    }

    /// Busca o histórico da tarefa aberta. Só a resposta do último pedido vale: o de antes pode
    /// chegar depois, sem a passagem que o trouxe.
    fn carregar_passagens(&mut self, credencial: &Credencial, abertura: u64, tarefa_id: &str, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        aberta.pedido_do_historico += 1;
        let pedido = aberta.pedido_do_historico;
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        let (do_caminho, da_tarefa) = (tarefa_id.to_owned(), tarefa_id.to_owned());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_passagens(&do_pedido, &do_caminho),
            move |janela, resposta, cx| janela.ao_receber_passagens(&da_resposta, abertura, &da_tarefa, pedido, resposta, cx),
        );
    }

    fn ao_receber_passagens(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        tarefa_id: &str,
        pedido: u64,
        resposta: Result<ListaPassagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        if aberta.pedido_do_historico != pedido {
            return;
        }
        match resposta {
            Ok(mut lista) => {
                lista.passagens.sort_by_key(|passagem| passagem.seq);
                aberta.passagens = lista.passagens;
                aberta.carga_do_historico = Carga::Pronta;
            }
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(_) => aberta.carga_do_historico = Carga::Falhou,
        }
        // O histórico fica acima da conversa, na mesma rolagem: quando ele muda de tamanho, quem
        // estava no fim continua no fim.
        acompanhar_o_fim(&mut aberta.leitura, false);
        cx.notify();
    }

    /// A tarefa trocou de coluna por um pedido deste app: se é a que está aberta, o histórico dela
    /// é buscado de novo.
    fn buscar_historico_da_tarefa_aberta(&mut self, credencial: &Credencial, tarefa_id: &str, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &sessao.lugar else { return };
        let Some(abertura) = aberto.tarefa.as_ref().filter(|aberta| aberta.tarefa_id == tarefa_id).map(|aberta| aberta.abertura) else {
            return;
        };
        self.carregar_passagens(credencial, abertura, tarefa_id, cx);
    }

    /// "Buscar de novo", na tarefa aberta: pede outra vez o que falhou, a conversa, o histórico ou os dois.
    fn buscar_tarefa_aberta_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let na_tela = match &mut aberto.arquivadas {
            Some(arquivadas) => arquivadas.aberta.as_mut(),
            None => aberto.tarefa.as_mut(),
        };
        let Some(aberta) = na_tela else { return };
        let (conversa, historico) = (aberta.carga_da_conversa == Carga::Falhou, aberta.carga_do_historico == Carga::Falhou);
        if conversa {
            aberta.carga_da_conversa = Carga::Carregando;
        }
        if historico {
            aberta.carga_do_historico = Carga::Carregando;
        }
        let (credencial, abertura, tarefa_id) = (sessao.credencial.clone(), aberta.abertura, aberta.tarefa_id.clone());
        cx.notify();
        if conversa {
            self.carregar_mensagens_da_tarefa(&credencial, abertura, &tarefa_id, cx);
        }
        if historico {
            self.carregar_passagens(&credencial, abertura, &tarefa_id, cx);
        }
    }

    /// Um evento do fluxo, depois de aplicado ao quadro. A tarefa aberta segue os eventos dela: os
    /// de turno entram na conversa, a troca de coluna pede o histórico de novo, e o aviso de que
    /// o app perdeu eventos refaz as duas buscas, numa abertura nova.
    pub(super) fn tarefa_aberta_do_fluxo(
        &mut self,
        credencial: &Credencial,
        evento: &Evento,
        no_quadro: &EfeitoNoQuadro,
        cx: &mut Context<Self>,
    ) {
        self.conferir_tarefa_aberta(credencial, false, cx);
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        // De cada tarefa aberta: a abertura, o id, e se é para buscar a conversa e o histórico.
        let mut buscas = Vec::new();
        for aberta in aberto.abertas() {
            if *evento == Evento::Ressincronizar {
                // O que ainda estava a caminho foi pedido antes do aviso, e não vale mais.
                sessao.aberturas_de_tarefa += 1;
                aberta.abertura = sessao.aberturas_de_tarefa;
                aberta.carregando_anteriores = false;
                buscas.push((aberta.abertura, aberta.tarefa_id.clone(), true, true));
                continue;
            }
            let recarregar = aberta.conversa.aplicar_da_tarefa(&aberta.tarefa_id, evento) == Efeito::Recarregar;
            // Só o que é da conversa desta tarefa mexe nela. Quem lia mais acima continua onde estava.
            if tarefa_do_evento(evento) == Some(aberta.tarefa_id.as_str()) {
                acompanhar_o_fim(&mut aberta.leitura, true);
            }
            let mudou_de_coluna = matches!(no_quadro, EfeitoNoQuadro::TarefaMudouDeColuna(tarefa_id) if *tarefa_id == aberta.tarefa_id);
            if recarregar || mudou_de_coluna {
                buscas.push((aberta.abertura, aberta.tarefa_id.clone(), recarregar, mudou_de_coluna));
            }
        }
        cx.notify();
        for (abertura, tarefa_id, conversa, historico) in buscas {
            if conversa {
                self.carregar_mensagens_da_tarefa(credencial, abertura, &tarefa_id, cx);
            }
            if historico {
                self.carregar_passagens(credencial, abertura, &tarefa_id, cx);
            }
        }
    }

    /// O quadro mudou. A tarefa aberta pelo cartão que não está mais nele foi arquivada: o painel
    /// dela fecha, e a pessoa volta às colunas. `daqui` diz que foi um pedido deste app que a
    /// arquivou; senão, a pessoa fica sabendo por quê.
    fn conferir_tarefa_aberta(&mut self, credencial: &Credencial, daqui: bool, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(tarefa_id) = aberto.tarefa.as_ref().map(|aberta| aberta.tarefa_id.clone()) else { return };
        if sessao.quadro.tarefa(&tarefa_id).is_some() {
            return;
        }
        aberto.tarefa = None;
        sessao.aberturas_de_tarefa += 1;
        // O evento do "Arquivar" deste app pode chegar antes da resposta do pedido: quem arquivou
        // foi a própria pessoa, e não há o que avisar.
        if !daqui && !sessao.quadro.em_curso(&tarefa_id) {
            sessao.aviso_do_quadro = Some(AVISO_DE_TAREFA_ARQUIVADA.into());
        }
        cx.notify();
    }

    /// "Voltar" e Esc, no quadro: fecha a camada de cima, uma por vez. A arquivada aberta volta à
    /// lista de arquivadas; a lista, ao que estava por baixo; a tarefa aberta, às colunas.
    pub(super) fn fechar_camada_do_quadro(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        match &mut aberto.arquivadas {
            Some(arquivadas) if arquivadas.aberta.is_some() => arquivadas.aberta = None,
            Some(_) => aberto.arquivadas = None,
            None if aberto.tarefa.is_some() => aberto.tarefa = None,
            None => return,
        }
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = None;
        cx.notify();
    }

    // --- O caminho até a tarefa de um pedido de aprovação ---------------------------------

    /// "Abrir a tarefa", na conversa de um bot que está rodando uma: leva à tarefa aberta, onde
    /// fica o cartão do pedido que ela tiver.
    pub(super) fn abrir_tarefa_do_bot(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(bot) = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id)) else { return };
        let Some(tarefa_id) = bot.tarefa_ativa.clone() else { return };
        let pendente = sessao.aprovacoes.da_tarefa(&tarefa_id).into_iter().find(|aprovacao| aprovacao.estado == AprovacaoEstado::Pendente);
        let aprovacao_id = pendente.map(|aprovacao| aprovacao.id.clone());
        let (credencial, bot_id) = (sessao.credencial.clone(), bot.id.clone());
        self.ir_a_tarefa(&credencial, &tarefa_id, aprovacao_id.as_deref(), &bot_id, cx);
    }

    /// Leva a pessoa a uma tarefa: o quadro do ambiente dela, com ela aberta e, se veio por um
    /// pedido de aprovação, com o cartão dele na tela. A tarefa que o app não conhece é buscada
    /// antes; se não vier, a pessoa vai à conversa do bot que a roda.
    pub(super) fn ir_a_tarefa(
        &mut self,
        credencial: &Credencial,
        tarefa_id: &str,
        aprovacao_id: Option<&str>,
        bot_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        sessao.aberturas_de_tarefa += 1;
        if sessao.quadro.tarefa(tarefa_id).is_some() {
            self.mostrar_tarefa(credencial, tarefa_id, aprovacao_id, bot_id, cx);
            return;
        }
        let ida = IdaATarefa {
            credencial: credencial.clone(),
            abertura: sessao.aberturas_de_tarefa,
            tarefa_id: tarefa_id.to_owned(),
            aprovacao_id: aprovacao_id.map(str::to_owned),
            bot_id: bot_id.to_owned(),
            revisao: sessao.quadro.revisao_da_tarefa(tarefa_id),
        };
        let (do_pedido, do_caminho) = (credencial.clone(), tarefa_id.to_owned());
        self.em_segundo_plano(
            cx,
            move |api| api.obter_tarefa(&do_pedido, &do_caminho),
            move |janela, resposta, cx| janela.ao_obter_tarefa(&ida, resposta, cx),
        );
    }

    fn ao_obter_tarefa(&mut self, ida: &IdaATarefa, resposta: Result<Tarefa, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&ida.credencial) else { return };
        // A pessoa foi a outro lugar enquanto a tarefa era buscada: fica onde está.
        if sessao.aberturas_de_tarefa != ida.abertura {
            return;
        }
        match resposta {
            Ok(tarefa) => {
                sessao.quadro.aplicar_resposta_da_tarefa(tarefa, ida.revisao);
                cx.notify();
                self.mostrar_tarefa(&ida.credencial, &ida.tarefa_id, ida.aprovacao_id.as_deref(), &ida.bot_id, cx);
            }
            Err(erro) => {
                // A recusa do token desfaz o pareamento; o resto vira aviso, na conversa do bot.
                self.conferir::<()>(&ida.credencial, Err(erro), cx);
                if self.sessao_de(&ida.credencial).is_some() {
                    self.ir_a_conversa_do_bot(&ida.credencial, ida.bot_id.clone(), cx);
                }
            }
        }
    }

    /// Abre o quadro do ambiente da tarefa, com ela aberta. A que o quadro não tem, arquivada ou
    /// de um ambiente que o app não conhece, não tem painel: a pessoa vai à conversa do bot.
    fn mostrar_tarefa(
        &mut self,
        credencial: &Credencial,
        tarefa_id: &str,
        aprovacao_id: Option<&str>,
        bot_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let do_quadro = sessao.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.ambiente_id.clone());
        let Some(ambiente_id) = do_quadro.filter(|ambiente_id| sessao.quadro.ambiente(ambiente_id).is_some()) else {
            self.ir_a_conversa_do_bot(credencial, bot_id.to_owned(), cx);
            return;
        };
        sessao.aviso_do_quadro = None;
        cx.notify();
        // O teclado sai do campo de mensagem, que deixa a tela, e não vai a botão nenhum: quem
        // chega por um aviso não decide com o Enter que já estava apertando.
        if !sessao.com_algo_por_cima() {
            self.foco_pendente = Some(self.foco.clone());
        }
        let Some(sessao) = self.sessao_de(credencial) else { return };
        // A tarefa já está aberta: fica como está, com o que a pessoa já leu, e só o cartão vem para a tela.
        if let Lugar::Quadro(aberto) = &mut sessao.lugar
            && aberto.ambiente_id == ambiente_id
            && let Some(aberta) = aberto.tarefa.as_ref().filter(|aberta| aberta.tarefa_id == tarefa_id)
        {
            if let Some(aprovacao_id) = aprovacao_id {
                aberta.rolar_ate_o_pedido(&sessao.aprovacoes, aprovacao_id);
            }
            aberto.arquivadas = None;
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        let mut aberta = TarefaAberta::nova(abertura, tarefa_id, None);
        aberta.mostrar_pedido = aprovacao_id.map(str::to_owned);
        sessao.lugar = Lugar::Quadro(Box::new(QuadroAberto { ambiente_id, tarefa: Some(aberta), arquivadas: None, templates: None }));
        self.buscar_tarefa_aberta(credencial, abertura, tarefa_id, cx);
    }

    // --- Arquivadas -----------------------------------------------------------------------

    /// "Arquivadas", no cabeçalho do quadro: a lista é buscada a cada abertura.
    fn abrir_arquivadas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        // A tela de templates a esconderia: quem pediu as arquivadas quer vê-las.
        if sessao.sair_da_tela_de_templates() {
            self.foco_pendente = Some(self.foco.clone());
            cx.notify();
        }
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if aberto.arquivadas.is_some() {
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        aberto.arquivadas = Some(Arquivadas { abertura, carga: Carga::Carregando, tarefas: Vec::new(), aviso: None, aberta: None });
        sessao.aviso_do_quadro = None;
        let (do_pedido, da_resposta, ambiente_id) = (sessao.credencial.clone(), sessao.credencial.clone(), aberto.ambiente_id.clone());
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.listar_tarefas(&do_pedido, &ambiente_id, true),
            move |janela, resposta, cx| janela.ao_listar_arquivadas(&da_resposta, abertura, resposta, cx),
        );
    }

    fn ao_listar_arquivadas(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<ListaTarefas, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        // A lista de uma abertura que já fechou não entra na que a pessoa abriu depois.
        let Some(arquivadas) = aberto.arquivadas.as_mut().filter(|arquivadas| arquivadas.abertura == abertura) else { return };
        match resposta {
            // O servidor manda as arquivadas junto com as ativas, que o quadro já tem.
            Ok(lista) => {
                arquivadas.tarefas = so_as_arquivadas(lista.tarefas);
                arquivadas.carga = Carga::Pronta;
                arquivadas.aviso = None;
            }
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(erro) => {
                arquivadas.carga = Carga::Falhou;
                arquivadas.aviso = Some(mensagem_da_recusa(&erro).into());
            }
        }
        cx.notify();
    }

    /// O clique numa arquivada da lista: a tarefa abre por cima da lista, sem botão de ação.
    fn abrir_arquivada(&mut self, tarefa_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(arquivadas) = &mut aberto.arquivadas else { return };
        let Some(tarefa) = arquivadas.tarefas.iter().find(|tarefa| tarefa.id == tarefa_id).cloned() else { return };
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        arquivadas.aberta = Some(TarefaAberta::nova(abertura, tarefa_id, Some(tarefa)));
        let credencial = sessao.credencial.clone();
        cx.notify();
        self.buscar_tarefa_aberta(&credencial, abertura, tarefa_id, cx);
    }

    /// "Fechar", na lista de arquivadas: volta ao que estava por baixo dela.
    fn fechar_arquivadas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if aberto.arquivadas.take().is_some() {
            sessao.aberturas_de_tarefa += 1;
            cx.notify();
        }
    }

    // --- Desenho da tarefa aberta e das arquivadas ------------------------------------------

    /// Um botão de ação da tarefa aberta. Com um pedido a caminho sobre ela, fica apagado e não
    /// responde; depois do aceite de parar, diz "Parando…" até ela sair de Rodando.
    fn desenhar_acao_da_tarefa(sessao: &SessaoAberta, tarefa: &Tarefa, acao: Acao, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let parando = acao == Acao::Parar && sessao.quadro.parando(&tarefa.id);
        let espera = parando || sessao.quadro.em_curso(&tarefa.id);
        let seletor = seletor_da_acao(acao);
        let base =
            botao(seletor, if parando { "Parando…" } else { acao.rotulo() }, false).flex_none().debug_selector(move || seletor.into());
        if espera {
            base.text_color(tema::texto_apagado()).cursor_default()
        } else {
            let tarefa_id = tarefa.id.clone();
            base.on_click(cx.listener(move |janela, _, _, cx| janela.agir_na_tarefa(&tarefa_id, acao, cx)))
        }
    }

    /// A tarefa aberta, no lugar das colunas: o que ela é, os botões da coluna dela e, rolando
    /// juntos, a descrição, o histórico e a conversa, com os pedidos de aprovação no meio.
    fn desenhar_tarefa_aberta(&self, sessao: &SessaoAberta, aberta: &TarefaAberta, descendo: bool, cx: &mut Context<Self>) -> gpui::Div {
        let voltar = botao("voltar-ao-quadro", "Voltar", false)
            .flex_none()
            .debug_selector(|| "voltar-ao-quadro".into())
            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_camada_do_quadro(cx)));
        let painel = div().flex_1().min_h_0().flex().flex_col().debug_selector(|| "tarefa-aberta".into());
        // A arquivada vem da lista de arquivadas; a outra, do quadro, que a mantém em dia.
        let Some(tarefa) = aberta.arquivada.as_ref().or_else(|| sessao.quadro.tarefa(&aberta.tarefa_id)) else {
            return painel.child(div().p_3().flex().child(voltar));
        };
        let bot = sessao.bots.iter().find(|bot| bot.id == tarefa.bot_id);
        let nome_do_bot = bot.map(|bot| bot.nome.as_str());
        let cor_do_bot = bot.map(cor_de).unwrap_or_else(|| tema::cor_de_bot(cor_automatica(&tarefa.bot_id)));
        let cartao = sessao.quadro.cartao(tarefa, nome_do_bot, &sessao.aprovacoes);
        let onde = match tarefa.arquivada_em {
            Some(_) => format!("{} · arquivada", rotulo_da_coluna(tarefa.coluna)),
            None => rotulo_da_coluna(tarefa.coluna).to_owned(),
        };
        let selo = cartao
            .selo
            .map(|selo| texto_pequeno(selo.rotulo().to_owned(), cor_do_selo(&selo)).flex_none().debug_selector(|| "selo-da-tarefa".into()));
        let mut dados = vec![cartao.de_quem];
        dados.extend(dados_da_tarefa(tarefa));
        // A arquivada e a tarefa em Revisão não têm ação nenhuma.
        let acoes = sessao.quadro.acoes(tarefa);
        let botoes = (!acoes.is_empty()).then(|| {
            div().flex().flex_wrap().gap_2().children(acoes.into_iter().map(|acao| Self::desenhar_acao_da_tarefa(sessao, tarefa, acao, cx)))
        });
        let topo = div()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(tema::divisoria())
            .child(
                div().flex().items_center().gap_3().child(voltar).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(tema::texto_forte())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .debug_selector(|| "titulo-da-tarefa".into())
                        .child(cartao.titulo),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(texto_pequeno(onde, tema::texto_forte()).flex_none())
                    .children(selo)
                    .child(texto_pequeno(dados.join(" · "), tema::texto_secundario()).flex_1().min_w_0().truncate()),
            )
            .children(botoes);

        // A descrição, até seis linhas, e depois rola por dentro.
        let descricao = (!tarefa.descricao.is_empty()).then(|| {
            div()
                .id("descricao-da-tarefa")
                .w_full()
                .min_w_0()
                .max_h(px(6. * tema::ALTURA_DA_LINHA))
                .overflow_y_scroll()
                .whitespace_normal()
                .text_color(tema::texto())
                .child(tarefa.descricao.clone())
        });
        let sem_historico = match aberta.carga_do_historico {
            Carga::Carregando if aberta.passagens.is_empty() => Some("Buscando o histórico…"),
            Carga::Falhou => Some("Não foi possível buscar o histórico."),
            Carga::Carregando | Carga::Pronta => None,
        };
        let historico = div()
            .flex()
            .flex_col()
            .debug_selector(|| "historico-da-tarefa".into())
            .child(rotulo_do_campo("Histórico"))
            .children(aberta.passagens.iter().map(|passagem| texto_pequeno(linha_da_passagem(passagem), tema::texto())))
            .children(sem_historico.map(|texto| texto_pequeno(texto, tema::texto_apagado())));
        let da_tarefa = sessao.aprovacoes.da_tarefa(&aberta.tarefa_id);
        let itens = intercalar(&aberta.conversa.mensagens, &da_tarefa);
        let sem_conversa = itens.is_empty().then_some(match aberta.carga_da_conversa {
            Carga::Carregando => "Buscando a conversa…",
            Carga::Pronta => "Esta tarefa ainda não rodou.",
            Carga::Falhou => "Não foi possível buscar a conversa.",
        });
        let sobre = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .children(descricao)
            .child(historico)
            .child(rotulo_do_campo("Conversa"))
            .children(sem_conversa.map(|texto| texto_pequeno(texto, tema::texto_apagado())));

        // Quem fala na conversa da tarefa é o bot dela; quem pede é a tarefa, não a pessoa.
        let nome = nome_do_bot.unwrap_or("Bot");
        let itens: Vec<gpui::Div> = itens
            .iter()
            .enumerate()
            .map(|(indice, item)| match item {
                Item::Mensagem(mensagem) => Self::desenhar_mensagem(mensagem, nome, cor_do_bot, "Tarefa"),
                Item::Aprovacao(aprovacao) => self.desenhar_aprovacao(sessao, aprovacao, indice, cx),
            })
            .collect();
        let anteriores = aberta.conversa.tem_mais.then(|| {
            div().w_full().flex_none().flex().justify_center().child(
                botao(
                    "tarefa-carregar-anteriores",
                    if aberta.carregando_anteriores { "Carregando…" } else { "Carregar mensagens anteriores" },
                    false,
                )
                .debug_selector(|| "tarefa-carregar-anteriores".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.carregar_anteriores_da_tarefa(cx))),
            )
        });
        // Quem lê mais acima volta ao fim por aqui; o rótulo diz se chegou algo enquanto isso.
        let descer = (!descendo && !no_fim(&aberta.leitura.rolagem)).then(|| {
            let rotulo = if aberta.leitura.novidade_abaixo { "Novas mensagens" } else { "Ir para o fim" };
            div().absolute().bottom_3().right_6().child(
                botao("tarefa-descer", rotulo, aberta.leitura.novidade_abaixo)
                    .debug_selector(|| "tarefa-descer".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.descer_na_tarefa(cx))),
            )
        });
        // Uma busca da tarefa falhou: a pessoa sabe e pode pedir de novo.
        let falhou = aberta.carga_da_conversa == Carga::Falhou || aberta.carga_do_historico == Carga::Falhou;
        let sem_tudo = falhou.then(|| {
            div()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .gap_3()
                .border_t_1()
                .border_color(tema::divisoria())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(tema::estado_de_aviso())
                        .debug_selector(|| "tarefa-sem-tudo".into())
                        .child("Não foi possível buscar tudo desta tarefa."),
                )
                .child(
                    botao("tarefa-buscar-de-novo", "Buscar de novo", false)
                        .flex_none()
                        .debug_selector(|| "tarefa-buscar-de-novo".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_tarefa_aberta_de_novo(cx))),
                )
        });
        painel
            .child(topo)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("conversa-da-tarefa")
                            .debug_selector(|| "conversa-da-tarefa".into())
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&aberta.leitura.rolagem)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            // A ordem dos filhos é a que `posicao_na_conversa` conta, com
                            // `FILHOS_ANTES_DA_CONVERSA` blocos antes dela.
                            .child(sobre)
                            .children(anteriores)
                            .children(itens),
                    )
                    .children(descer),
            )
            .children(sem_tudo)
    }

    /// A lista de arquivadas do ambiente, só de leitura: o título, de quem é e como acabou.
    fn desenhar_arquivadas(sessao: &SessaoAberta, arquivadas: &Arquivadas, cx: &mut Context<Self>) -> gpui::Div {
        let linhas: Vec<_> = arquivadas
            .tarefas
            .iter()
            .enumerate()
            .map(|(indice, tarefa)| {
                let nome_do_bot = sessao.bots.iter().find(|bot| bot.id == tarefa.bot_id).map(|bot| bot.nome.as_str());
                let cartao = sessao.quadro.cartao(tarefa, nome_do_bot, &sessao.aprovacoes);
                let como_acabou = match &cartao.selo {
                    Some(selo) => format!("{} · {}", rotulo_da_coluna(tarefa.coluna), selo.rotulo()),
                    None => rotulo_da_coluna(tarefa.coluna).to_owned(),
                };
                let tarefa_id = tarefa.id.clone();
                div()
                    .id(("arquivada", indice))
                    .debug_selector(move || format!("arquivada-{indice}"))
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
                    .child(div().flex_1().min_w_0().truncate().text_color(tema::texto_forte()).child(cartao.titulo))
                    .child(texto_pequeno(cartao.de_quem, tema::texto_secundario()).flex_none().max_w(px(220.)).truncate())
                    .child(texto_pequeno(como_acabou, tema::texto_secundario()).flex_none())
                    .on_click(cx.listener(move |janela, _, _, cx| janela.abrir_arquivada(&tarefa_id, cx)))
            })
            .collect();
        let sem_lista = match arquivadas.carga {
            Carga::Carregando => Some("Buscando as arquivadas…"),
            Carga::Pronta if linhas.is_empty() => Some("Nenhuma tarefa arquivada neste ambiente."),
            Carga::Pronta | Carga::Falhou => None,
        };
        let falha = arquivadas.aviso.clone().map(|texto| {
            div().px_4().pb_2().text_color(tema::estado_de_erro()).debug_selector(|| "arquivadas-sem-lista".into()).child(texto)
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "arquivadas".into())
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Arquivadas"),
                    )
                    .child(
                        botao("fechar-arquivadas", "Fechar", false)
                            .flex_none()
                            .debug_selector(|| "fechar-arquivadas".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_arquivadas(cx))),
                    ),
            )
            .children(sem_lista.map(|texto| texto_pequeno(texto, tema::texto_secundario()).px_4().pb_2()))
            .children(falha)
            .child(
                div()
                    .id("lista-de-arquivadas")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(linhas),
            )
    }
}

pub(super) const AVISO_DE_TEMPLATE_APAGADO: &str = "O template foi apagado em outro aparelho.";

impl Janela {
    // --- A tela de templates --------------------------------------------------------------

    /// "Templates", no cabeçalho do quadro: a lista deles toma o lugar do que o quadro mostra, por
    /// cima também da tarefa aberta e das arquivadas, que continuam por baixo.
    fn abrir_templates(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if aberto.templates.is_some() {
            return;
        }
        aberto.templates = Some(TelaDeTemplates { formulario: None });
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = None;
        // A lista não tem campo: o teclado fica na janela.
        self.foco_pendente = Some(self.foco.clone());
        cx.notify();
    }

    /// "Fechar", na lista de templates, e o Esc depois do formulário: volta ao que estava por baixo.
    pub(super) fn fechar_templates(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if !sessao.sair_da_tela_de_templates() {
            return;
        }
        if sessao.formulario.is_none() && sessao.motores.is_none() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
        }
        cx.notify();
    }

    /// Esc na tela de templates: fecha o formulário, se há um, e senão a tela. Devolve `false` se
    /// ela não estava aberta: o Esc é de outra camada.
    pub(super) fn fechar_camada_de_templates(&mut self, cx: &mut Context<Self>) -> bool {
        let Tela::Sessao(sessao) = &self.tela else { return false };
        let Some(templates) = sessao.tela_de_templates() else { return false };
        if templates.formulario.is_some() {
            self.fechar_formulario_de_template(None, cx);
        } else {
            self.fechar_templates(cx);
        }
        true
    }

    /// Abre o formulário de template no lugar da lista: vazio para um novo, ou com o template.
    fn abrir_formulario_de_template(&mut self, template_id: Option<&str>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.tela_de_templates().is_none() {
            return;
        }
        let template = match template_id {
            Some(template_id) => {
                let Some(template) = sessao.quadro.template(template_id) else { return };
                Some(template.clone())
            }
            None => None,
        };
        let campos = template.as_ref().map(campos_do_template).unwrap_or_default();
        let nome = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Como o template aparece na lista", limites::NOME_TEMPLATE, cx);
            campo.definir(&campos.nome, cx);
            campo
        });
        // Nas instruções, Enter quebra a linha: o que salva é o botão, ou Enter no nome.
        let instrucoes = cx.new(|cx| {
            let mut campo = CampoDeTexto::area("O que o bot precisa saber para este papel", limites::INSTRUCOES, (6, 14), false, cx);
            campo.definir(&campos.instrucoes, cx);
            campo
        });
        let confirmado = cx.subscribe(&nome, |janela: &mut Self, _, _: &Confirmado, cx| janela.salvar_template(cx));
        self.foco_pendente = Some(nome.focus_handle(cx));
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        sessao.aviso_do_quadro = None;
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(templates) = &mut aberto.templates else { return };
        templates.formulario =
            Some(FormularioDeTemplate { abertura, template, nome, instrucoes, tentou: false, pedido: None, _confirmado: confirmado });
        cx.notify();
    }

    /// Fecha o formulário de template, sem salvar, e volta à lista. O pedido que ele já mandou
    /// segue, e a resposta vale para o quadro. `aviso` diz à pessoa por que ele fechou sozinho.
    fn fechar_formulario_de_template(&mut self, aviso: Option<SharedString>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(templates) = &mut aberto.templates else { return };
        if templates.formulario.take().is_none() {
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = aviso;
        // A lista não tem campo: o teclado fica na janela.
        if sessao.formulario.is_none() && sessao.motores.is_none() {
            self.foco_pendente = Some(self.foco.clone());
        }
        cx.notify();
    }

    /// O quadro mudou, pela foto ou pelo fluxo. O formulário cujo template não existe mais fecha, e a
    /// pessoa fica sabendo por quê, menos quando foi ela mesma quem o apagou.
    fn conferir_formulario_de_template(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(formulario) = sessao.tela_de_templates().and_then(|templates| templates.formulario.as_ref()) else { return };
        let Some(template) = &formulario.template else { return };
        if sessao.quadro.template(&template.id).is_some() {
            return;
        }
        // O evento do "Apagar" deste app pode chegar antes da resposta do pedido: quem apagou foi a
        // própria pessoa, e não há o que avisar.
        let daqui = formulario.pedido == Some(PedidoDoTemplate::Apagar);
        self.fechar_formulario_de_template((!daqui).then(|| AVISO_DE_TEMPLATE_APAGADO.into()), cx);
    }

    /// O formulário de template desta sessão, se ainda for o da abertura que fez o pedido.
    fn formulario_de_template_de(&mut self, credencial: &Credencial, abertura: u64) -> Option<&mut FormularioDeTemplate> {
        let Lugar::Quadro(aberto) = &mut self.sessao_de(credencial)?.lugar else { return None };
        aberto.templates.as_mut()?.formulario.as_mut().filter(|formulario| formulario.abertura == abertura)
    }

    /// O pedido do formulário de template não deu certo: a frase vai ao aviso do quadro, e o
    /// formulário fica com o que a pessoa digitou. Se ele já fechou, não há a quem dizer.
    fn recusa_no_formulario_de_template(&mut self, credencial: &Credencial, abertura: u64, erro: &ErroApi, cx: &mut Context<Self>) {
        if matches!(erro, ErroApi::NaoAutenticado) {
            self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(formulario) = self.formulario_de_template_de(credencial, abertura) else { return };
        formulario.pedido = None;
        if let Some(sessao) = self.sessao_de(credencial) {
            sessao.aviso_do_quadro = Some(mensagem_da_recusa(erro).into());
        }
        cx.notify();
    }

    fn salvar_template(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.templates.as_mut().and_then(|templates| templates.formulario.as_mut()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.tentou = true;
        sessao.aviso_do_quadro = None;
        let entrada = match validar_template(&formulario.campos(cx)) {
            Ok(entrada) => entrada,
            Err(erros) => {
                // O teclado vai para o primeiro campo a corrigir.
                let a_corrigir = if erros.nome.is_some() { &formulario.nome } else { &formulario.instrucoes };
                self.foco_pendente = Some(a_corrigir.focus_handle(cx));
                cx.notify();
                return;
            }
        };
        let abertura = formulario.abertura;
        match &formulario.template {
            None => {
                formulario.pedido = Some(PedidoDoTemplate::Salvar);
                // O template que o app ainda não conhecia tem a revisão 0; se o fluxo o trouxe antes
                // da resposta, vale o do fluxo.
                let pedido = PedidoDeTemplate { credencial: credencial.clone(), abertura, revisao: 0 };
                self.em_segundo_plano(
                    cx,
                    move |api| api.criar_template(&credencial, &entrada),
                    move |janela, resposta, cx| janela.ao_salvar_template(&pedido, resposta, cx),
                );
            }
            Some(template) => match edicao_do_template(template, &entrada) {
                // Nada mudou: salvar é só fechar.
                None => self.fechar_formulario_de_template(None, cx),
                Some(edicao) => {
                    let template_id = template.id.clone();
                    let revisao = sessao.quadro.revisao_do_template(&template_id);
                    formulario.pedido = Some(PedidoDoTemplate::Salvar);
                    let pedido = PedidoDeTemplate { credencial: credencial.clone(), abertura, revisao };
                    self.em_segundo_plano(
                        cx,
                        move |api| api.editar_template(&credencial, &template_id, &edicao),
                        move |janela, resposta, cx| janela.ao_salvar_template(&pedido, resposta, cx),
                    );
                }
            },
        }
        cx.notify();
    }

    /// A resposta de criar ou de editar um template. Ela entra no quadro se o fluxo não o mudou no
    /// meio; o formulário só fecha se ainda é o que fez o pedido.
    fn ao_salvar_template(&mut self, pedido: &PedidoDeTemplate, resposta: Result<Template, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        let template = match resposta {
            Ok(template) => template,
            Err(erro) => return self.recusa_no_formulario_de_template(&pedido.credencial, pedido.abertura, &erro, cx),
        };
        sessao.quadro.aplicar_resposta_do_template(template, pedido.revisao);
        cx.notify();
        if self.formulario_de_template_de(&pedido.credencial, pedido.abertura).is_some() {
            self.fechar_formulario_de_template(None, cx);
        }
    }

    /// "Apagar template", no formulário de edição. Não pede confirmação: o servidor só apaga o
    /// template que nenhuma tarefa viva usa, e a recusa vira frase.
    fn apagar_template(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.templates.as_mut().and_then(|templates| templates.formulario.as_mut()) else { return };
        let Some(template_id) = formulario.template.as_ref().map(|template| template.id.clone()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.pedido = Some(PedidoDoTemplate::Apagar);
        let pedido = PedidoDeTemplate { credencial: credencial.clone(), abertura: formulario.abertura, revisao: 0 };
        sessao.aviso_do_quadro = None;
        let da_resposta = template_id.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.apagar_template(&credencial, &template_id),
            move |janela, resposta, cx| janela.depois_de_apagar_template(&pedido, &da_resposta, resposta, cx),
        );
        cx.notify();
    }

    fn depois_de_apagar_template(
        &mut self,
        pedido: &PedidoDeTemplate,
        template_id: &str,
        resposta: Result<(), ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        if let Err(erro) = resposta {
            return self.recusa_no_formulario_de_template(&pedido.credencial, pedido.abertura, &erro, cx);
        }
        sessao.quadro.tirar_template(template_id);
        cx.notify();
        if self.formulario_de_template_de(&pedido.credencial, pedido.abertura).is_some() {
            self.fechar_formulario_de_template(None, cx);
        }
    }

    // --- Desenho --------------------------------------------------------------------------

    /// A tela de templates, no lugar do que o quadro mostra: a lista, ou o formulário de um.
    fn desenhar_templates(sessao: &SessaoAberta, templates: &TelaDeTemplates, cx: &mut Context<Self>) -> gpui::Div {
        if let Some(formulario) = &templates.formulario {
            return Self::desenhar_formulario_de_template(formulario, cx);
        }
        let linhas: Vec<_> = sessao
            .quadro
            .templates()
            .iter()
            .enumerate()
            .map(|(indice, template)| {
                let template_id = template.id.clone();
                // A primeira linha das instruções diz do que o template trata.
                let resumo = template.instrucoes.lines().next().unwrap_or_default().to_owned();
                div()
                    .id(("template", indice))
                    .debug_selector(move || format!("template-{indice}"))
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
                    .child(div().flex_1().min_w_0().truncate().text_color(tema::texto_forte()).child(template.nome.clone()))
                    .child(texto_pequeno(resumo, tema::texto_secundario()).flex_none().max_w(px(260.)).truncate())
                    .on_click(cx.listener(move |janela, _, _, cx| janela.abrir_formulario_de_template(Some(&template_id), cx)))
            })
            .collect();
        let vazia = linhas.is_empty().then(|| texto_pequeno("Nenhum template.", tema::texto_secundario()).px_4().pb_2());
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "templates-da-tela".into())
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Templates"),
                    )
                    .child(
                        botao("novo-template", "Novo template", true)
                            .flex_none()
                            .debug_selector(|| "novo-template".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario_de_template(None, cx))),
                    )
                    .child(
                        botao("fechar-templates", "Fechar", false)
                            .flex_none()
                            .debug_selector(|| "fechar-templates".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_templates(cx))),
                    ),
            )
            .child(
                texto_pequeno("O papel de um bot numa tarefa: as instruções do template vão junto com ela.", tema::texto_apagado())
                    .px_4()
                    .pb_2(),
            )
            .children(vazia)
            .child(
                div()
                    .id("lista-de-templates")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(linhas),
            )
    }

    /// O formulário de template: o título, o corpo, que rola, e os botões. Mesma forma dos outros
    /// formulários do quadro.
    fn desenhar_formulario_de_template(formulario: &FormularioDeTemplate, cx: &mut Context<Self>) -> gpui::Div {
        let erros = formulario.erros(cx);
        let titulo: SharedString = match &formulario.template {
            Some(template) => format!("Editar {}", template.nome).into(),
            None => "Novo template".into(),
        };
        let salvando = formulario.pedido == Some(PedidoDoTemplate::Salvar);
        // Só o template que existe pode ser apagado.
        let apagar = formulario.template.as_ref().map(|_| {
            let rotulo = if formulario.pedido == Some(PedidoDoTemplate::Apagar) { "Apagando…" } else { "Apagar template" };
            botao("apagar-template", rotulo, false)
                .debug_selector(|| "apagar-template".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.apagar_template(cx)))
        });
        let corpo = div()
            .w_full()
            .max_w(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .child(campo_com_aviso(
                "Nome",
                &formulario.nome,
                Some("Enter salva. Só um template que nenhuma tarefa em andamento usa pode ser apagado."),
                erros.nome,
                "aviso-do-nome-do-template",
            ))
            .child(campo_com_aviso(
                "Instruções",
                &formulario.instrucoes,
                Some("Enter quebra a linha. Para salvar, use o botão, ou Enter no nome."),
                erros.instrucoes,
                "aviso-das-instrucoes-do-template",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        botao("salvar-template", if salvando { "Salvando…" } else { "Salvar" }, true)
                            .debug_selector(|| "salvar-template".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.salvar_template(cx))),
                    )
                    .child(
                        botao("cancelar-template", "Cancelar", false)
                            .debug_selector(|| "cancelar-template".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_formulario_de_template(None, cx))),
                    )
                    .children(apagar),
            );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "formulario-de-template".into())
            .child(div().px_4().py_3().truncate().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(titulo))
            .child(div().id("formulario-de-template-corpo").flex_1().min_h_0().overflow_y_scroll().px_4().pb_4().child(corpo))
    }
}

fn aviso_do_campo(erro: String) -> gpui::Div {
    texto_pequeno(erro, tema::estado_de_erro())
}

/// Um campo de texto de um formulário do quadro, como o do formulário de bot, com o aviso dele
/// embaixo. O aviso tem nome de teste: é por ele que o teste vê a tela acompanhar o campo.
fn campo_com_aviso(
    rotulo: &'static str,
    campo: &Entity<CampoDeTexto>,
    explicacao: Option<&'static str>,
    erro: Option<String>,
    seletor: &'static str,
) -> gpui::Div {
    campo_do_formulario(rotulo, campo, explicacao, None)
        .children(erro.map(|erro| aviso_do_campo(erro).debug_selector(move || seletor.into())))
}

/// Um item de uma lista de escolha única do formulário de tarefa: o marcado tem a cor de destaque.
/// O item não passa da largura do formulário, e o texto que não cabe é cortado.
fn opcao_da_lista(id: impl Into<ElementId>, seletor: String, rotulo: impl Into<SharedString>, marcado: bool) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .debug_selector(move || seletor)
        .h(px(30.))
        .max_w_full()
        .px_3()
        .flex()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .child(div().min_w_0().truncate().child(rotulo.into()));
    if marcado {
        base.bg(tema::destaque()).text_color(tema::texto_no_destaque()).font_weight(gpui::FontWeight::SEMIBOLD)
    } else {
        base.bg(tema::elevado()).border_1().border_color(tema::borda_de_controle()).hover(|estilo| estilo.bg(tema::sob_o_mouse()))
    }
}

#[cfg(test)]
mod testes {
    //! O quadro dirigido pela janela, como em `janela::testes`: os cliques e as teclas são os de uma
    //! pessoa, e o que muda no servidor é feito por outro aparelho, pela API.

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use awikabot_cliente::api::Api;
    use awikabot_cliente::contrato::{
        Ambiente, AmbienteEntrada, Aprovacao, AprovacaoEstado, Bot, DecisaoAprovacao, DecisaoAprovacaoDecisao, Evento, Mensagem,
        MensagemEstado, MensagemPapel, MovimentoDaTarefa, MovimentoDaTarefaPara, PedidoTurno, TarefaEntrada, TemplateEdicao,
        TemplateEntrada,
    };
    use awikabot_cliente::fluxo::{Conexao, Sinal};
    use awikabot_cliente::servidor_de_teste::{Portao, RespostaFalsa, ServidorDeTeste, ServidorFalso, enviar_direto};
    use awikabot_cliente::sessao::Sessao;
    use gpui::{Entity, SystemNotificationResponse, TestAppContext, VisualTestContext};

    use super::super::DoFluxo;
    use super::super::testes::{
        aberta, abrir, abrir_com_bot, abrir_no_falso, aviso_da_sessao, botao_com_o_teclado, clicar, cofre_com, coluna_no_servidor,
        criar_bot_pela_api, esperar, esperar_fora, estados_dos_pedidos, na_tela, parear_pela_api, por_tarefa_na_fila, sessao_sem_servidor,
        texto_do_campo,
    };
    use super::*;

    const COLUNAS_DE_SEMPRE: [&str; 5] = ["coluna-backlog", "coluna-pronta", "coluna-rodando", "coluna-falhou", "coluna-concluida"];

    /// O ambiente cujo quadro está no lugar da conversa.
    fn no_quadro(janela: &Janela) -> Option<&str> {
        aberta(janela).and_then(SessaoAberta::ambiente_aberto)
    }

    fn ambientes_conhecidos(janela: &Janela) -> usize {
        aberta(janela).map_or(0, |sessao| sessao.quadro.ambientes().len())
    }

    fn coluna_no_app(janela: &Janela, tarefa_id: &str) -> Option<ColunaDaTarefa> {
        aberta(janela)?.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.coluna)
    }

    /// O selo que o cartão da tarefa mostra.
    fn selo_no_app(janela: &Janela, tarefa_id: &str) -> Option<Selo> {
        let sessao = aberta(janela)?;
        sessao.quadro.cartao(sessao.quadro.tarefa(tarefa_id)?, None, &sessao.aprovacoes).selo
    }

    /// A janela aberta num servidor com um bot, e o quadro de um ambiente que outro aparelho criou
    /// depois: o ambiente chega pelo fluxo de eventos, e a pessoa clica nele na lateral.
    fn abrir_com_quadro(cx: &mut TestAppContext) -> (ServidorDeTeste, Sessao, Bot, Ambiente, Entity<Janela>, VisualTestContext) {
        let (servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        esperar(&mut cx, &janela, "a foto do quadro, sem ambiente", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta && sessao.quadro.suporte() == Suporte::Sim)
        });
        assert!(!na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "coluna-backlog"));
        let ambiente: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
        esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
        clicar(&mut cx, "ambiente-0");
        janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(ambiente.id.as_str())));
        (servidor, guardada, bot, ambiente, janela, cx)
    }

    // --- Contra o servidor de verdade ------------------------------------------------------

    #[gpui::test]
    fn o_clique_no_ambiente_mostra_as_colunas_no_lugar_da_conversa_e_a_revisao_so_com_tarefa(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
        for coluna in COLUNAS_DE_SEMPRE {
            assert!(na_tela(&mut cx, coluna), "falta a coluna: {coluna}");
        }
        // Nenhum bot de hoje manda tarefa para a Revisão: vazia, ela não ocupa lugar.
        assert!(!na_tela(&mut cx, "coluna-revisao"));
        // A conversa saiu da tela, e a fila do servidor anda: não há faixa.
        assert!(!na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "esteira-parada"));
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(sessao.quadro.andando(), Some(true));
            assert!(sessao._espera_do_quadro.is_none());
        });
    }

    /// Com quem está o teclado: o campo de mensagem (`true`) ou outro lugar. O texto digitado não
    /// serve de prova: sem estar na tela, o campo não recebe o que se digita, com ou sem o teclado.
    fn teclado_no_campo_de_mensagem(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        cx.update(|window, cx| aberta(janela.read(cx)).is_some_and(|sessao| sessao.compositor.focus_handle(cx).is_focused(window)))
    }

    fn area(cx: &mut VisualTestContext, seletor: &'static str) -> gpui::Bounds<gpui::Pixels> {
        cx.run_until_parked();
        cx.debug_bounds(seletor).unwrap_or_else(|| panic!("não está na tela: {seletor}"))
    }

    #[gpui::test]
    fn a_secao_de_ambientes_fica_entre_os_bots_e_o_rodape_sem_tirar_nada_do_lugar(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        esperar(&mut cx, &janela, "a foto do quadro", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta)
        });
        // O topo e o rodapé da lateral, onde as provas visuais e o roteiro de atualização clicam.
        const DE_SEMPRE: [&str; 4] = ["novo-bot", "bot-0", "motores", "desparear"];
        let antes = DE_SEMPRE.map(|seletor| area(&mut cx, seletor));

        let _: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
        esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
        assert_eq!(DE_SEMPRE.map(|seletor| area(&mut cx, seletor)), antes);
        let (bot, ambiente, motores) = (antes[1], area(&mut cx, "ambiente-0"), antes[2]);
        assert!(bot.bottom() <= ambiente.top() && ambiente.bottom() <= motores.top(), "{bot:?} {ambiente:?} {motores:?}");
        assert!(ambiente.left() >= bot.left() && ambiente.right() <= bot.right(), "a linha do ambiente é da lateral: {ambiente:?}");

        // O quadro ocupa o lugar da conversa, ao lado da lateral, com as colunas lado a lado.
        clicar(&mut cx, "ambiente-0");
        assert_eq!(DE_SEMPRE.map(|seletor| area(&mut cx, seletor)), antes);
        let colunas = COLUNAS_DE_SEMPRE.map(|seletor| area(&mut cx, seletor));
        assert!(colunas[0].left() >= bot.right(), "{colunas:?}");
        for par in colunas.windows(2) {
            assert!(par[0].right() <= par[1].left() && par[0].top() == par[1].top(), "{par:?}");
            assert!(par[0].size.width >= px(LARGURA_MINIMA_DA_COLUNA));
        }
    }

    #[gpui::test]
    fn tarefa_criada_e_movida_por_outro_aparelho_aparece_muda_de_coluna_e_mostra_o_selo(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();

        let entrada = TarefaEntrada {
            bot_id: bot.id.clone(),
            template_id: None,
            titulo: "!comando ls -la".into(),
            descricao: None,
            prioridade: None,
        };
        let tarefa: Tarefa = enviar_direto(&credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
        esperar(&mut cx, &janela, "a tarefa no Backlog", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Backlog));
        assert!(na_tela(&mut cx, "tarefa-backlog-0") && !na_tela(&mut cx, "selo-backlog-0"));
        let (coluna, cartao) = (area(&mut cx, "coluna-backlog"), area(&mut cx, "tarefa-backlog-0"));
        assert!(coluna.left() <= cartao.left() && cartao.right() <= coluna.right() && coluna.top() < cartao.top(), "{coluna:?} {cartao:?}");

        // Posta na fila, com o bot e o ambiente livres, ela começa na hora e para no pedido de aprovação.
        let movimento = MovimentoDaTarefa { para: MovimentoDaTarefaPara::Pronta };
        let _: Tarefa = enviar_direto(&credencial, &format!("/v1/tarefas/{}/mover", tarefa.id), &movimento);
        esperar(&mut cx, &janela, "a tarefa rodando, à espera da pessoa", |janela| {
            coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
                && selo_no_app(janela, &tarefa.id) == Some(Selo::EsperaAprovacao)
        });
        assert!(na_tela(&mut cx, "tarefa-rodando-0") && na_tela(&mut cx, "selo-rodando-0"));
        assert!(!na_tela(&mut cx, "tarefa-backlog-0"));
        // O quadro só mostra: quem decide é o cartão, na conversa do bot.
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "negar"));
        let pedido = janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            let resumo = sessao.quadro.resumo_do_ambiente(&ambiente.id, &sessao.aprovacoes);
            assert_eq!(resumo.rotulo().as_deref(), Some("aguardando aprovação"));
            sessao.aprovacoes.do_bot(&bot.id)[0].clone()
        });

        Api::new()
            .decidir_aprovacao(&credencial, &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar })
            .expect("aprovar de outro aparelho");
        esperar(&mut cx, &janela, "a tarefa concluída", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Concluida));
        assert!(na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "selo-concluida-0"));
        assert!(!na_tela(&mut cx, "tarefa-rodando-0"));

        // Uma tarefa longa roda sem esperar ninguém; parada por outro aparelho, vai a Falhou com o desfecho.
        let longa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "Tarefa longa", Some("palavra ".repeat(600).trim_end().into()));
        esperar(&mut cx, &janela, "a tarefa longa rodando", |janela| selo_no_app(janela, &longa.id) == Some(Selo::Rodando));
        assert!(na_tela(&mut cx, "tarefa-rodando-0") && na_tela(&mut cx, "selo-rodando-0"));
        Api::new().parar_tarefa(&credencial, &longa.id).expect("parar de outro aparelho");
        esperar(&mut cx, &janela, "a tarefa longa em Falhou", |janela| coluna_no_app(janela, &longa.id) == Some(ColunaDaTarefa::Falhou));
        janela.read_with(&cx, |janela, _| assert_eq!(selo_no_app(janela, &longa.id), Some(Selo::Desfecho("parada".into()))));
        assert!(na_tela(&mut cx, "tarefa-falhou-0") && na_tela(&mut cx, "selo-falhou-0"));
        assert_eq!(coluna_no_servidor(&credencial, &longa), ColunaDaTarefa::Falhou);
    }

    #[gpui::test]
    fn o_clique_num_bot_volta_a_conversa_dele_com_o_rascunho_e_o_teclado_no_campo(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        cx.simulate_input("rascunho");
        let _: Ambiente = enviar_direto(&guardada.credencial(), "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
        esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);

        clicar(&mut cx, "ambiente-0");
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar"));
        // O campo de mensagem não está na tela, e o teclado não fica nele; o rascunho continua lá.
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
        // Um clique numa área vazia do quadro também não devolve o teclado ao campo.
        let coluna = area(&mut cx, "coluna-backlog");
        cx.simulate_click(coluna.center(), gpui::Modifiers::none());
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
        assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho");

        clicar(&mut cx, "bot-0");
        janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), None));
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog"));
        assert!(teclado_no_campo_de_mensagem(&janela, &mut cx));
        assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho");
        cx.simulate_input(" de volta");
        assert_eq!(texto_do_campo(&janela, &mut cx), "rascunho de volta");
    }

    #[gpui::test]
    fn tab_no_quadro_nao_derruba_o_app_nem_leva_o_teclado_ao_cartao_que_nao_esta_na_tela(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
        // O bot selecionado tem um pedido pendente, cujo cartão está na conversa, fora da tela.
        Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
        esperar(&mut cx, &janela, "o pedido pendente do bot", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        assert!(!na_tela(&mut cx, "aprovar"));

        // O quadro não tem campo nem botão no percurso: o Tab não tem para onde ir.
        for tecla in ["tab", "tab", "shift-tab", "space", "enter"] {
            cx.simulate_keystrokes(tecla);
        }
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente], "ninguém decide o que não está vendo");
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        assert!(na_tela(&mut cx, "coluna-backlog"));

        // De volta à conversa, o cartão está lá, e o Tab chega ao botão dele.
        clicar(&mut cx, "bot-0");
        assert!(na_tela(&mut cx, "aprovar"));
        cx.simulate_keystrokes("tab");
        assert!(matches!(botao_com_o_teclado(&janela, &mut cx), Some((_, DecisaoAprovacaoDecisao::Aprovar))));
    }

    #[gpui::test]
    fn ambiente_apagado_em_outro_aparelho_fecha_o_quadro_dele_com_o_aviso(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();

        // Outro ambiente apagado não mexe no quadro aberto.
        let outro: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Outro".into() });
        esperar(&mut cx, &janela, "os dois ambientes na lateral", |janela| ambientes_conhecidos(janela) == 2);
        Api::new().apagar_ambiente(&credencial, &outro.id).expect("apagar o outro");
        esperar(&mut cx, &janela, "só o ambiente aberto na lateral", |janela| ambientes_conhecidos(janela) == 1);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
            assert_eq!(aviso_da_sessao(janela), None);
        });
        assert!(na_tela(&mut cx, "coluna-backlog"));

        Api::new().apagar_ambiente(&credencial, &ambiente.id).expect("apagar o aberto");
        esperar(&mut cx, &janela, "de volta à conversa", |janela| no_quadro(janela).is_none());
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela).as_deref(), Some(AVISO_DE_AMBIENTE_APAGADO)));
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "ambiente-0"));
        // O teclado voltou ao campo de mensagem.
        cx.simulate_input("oi");
        assert_eq!(texto_do_campo(&janela, &mut cx), "oi");
    }

    #[gpui::test]
    fn a_tela_de_motores_e_o_formulario_abrem_por_cima_do_quadro_e_fechar_volta_a_ele(cx: &mut TestAppContext) {
        let (_servidor, _guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let por_cima = |janela: &Janela| {
            let sessao = aberta(janela).expect("sessão");
            (sessao.motores.is_some(), sessao.formulario.is_some(), sessao.ambiente_aberto().map(str::to_owned))
        };
        let aberto = Some(ambiente.id.clone());

        clicar(&mut cx, "motores");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (true, false, aberto.clone())));
        assert!(!na_tela(&mut cx, "coluna-backlog"));
        clicar(&mut cx, "fechar-motores");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, aberto.clone())));
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar"));
        // Fechada a tela, o teclado fica na janela, não no campo de mensagem, que não está na tela.
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));

        clicar(&mut cx, "novo-bot");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, true, aberto.clone())));
        assert!(!na_tela(&mut cx, "coluna-backlog"));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, aberto.clone())));
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar"));
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));

        // O clique no ambiente fecha o que estava por cima, como o clique num bot.
        clicar(&mut cx, "motores");
        clicar(&mut cx, "ambiente-0");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, aberto.clone())));
        assert!(na_tela(&mut cx, "coluna-backlog"));
    }

    #[gpui::test]
    fn com_o_quadro_aberto_o_clique_no_aviso_do_sistema_leva_a_conversa_do_bot_que_pediu(cx: &mut TestAppContext) {
        let (_servidor, guardada, _primeiro, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let segundo = criar_bot_pela_api(&guardada, "Vigia");
        esperar(&mut cx, &janela, "segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));

        cx.deactivate_window();
        Api::new().enviar_turno(&guardada.credencial(), &segundo.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
        esperar(&mut cx, &janela, "pedido do segundo bot conhecido", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&segundo.id))
        });
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

        // O cartão do pedido fica na conversa: o clique no aviso sai do quadro.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "a conversa do segundo bot no lugar do quadro", |janela| {
            no_quadro(janela).is_none() && aberta(janela).is_some_and(|sessao| sessao.selecionado.as_deref() == Some(segundo.id.as_str()))
        });
        assert!(na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "coluna-backlog"));
    }

    // --- Ações e formulários, contra o servidor de verdade ----------------------------------

    /// O formulário do quadro que está na área central.
    fn formulario(janela: &Janela) -> Option<&FormularioDoQuadro> {
        aberta(janela)?.formulario_do_quadro.as_ref()
    }

    fn do_ambiente(janela: &Janela) -> Option<&FormularioDeAmbiente> {
        match &formulario(janela)?.qual {
            Qual::Ambiente(formulario) => Some(formulario),
            Qual::Tarefa(_) => None,
        }
    }

    fn da_tarefa(janela: &Janela) -> Option<&FormularioDeTarefa> {
        match &formulario(janela)?.qual {
            Qual::Tarefa(formulario) => Some(formulario),
            Qual::Ambiente(_) => None,
        }
    }

    /// A frase que o quadro e os formulários dele mostram depois de um pedido que não deu certo.
    fn aviso_do_quadro(janela: &Janela) -> Option<String> {
        aberta(janela).and_then(|sessao| sessao.aviso_do_quadro.as_ref()).map(ToString::to_string)
    }

    /// O que está no nome do formulário de ambiente, e o aviso que o campo mostra.
    fn nome_e_aviso(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, Option<String>) {
        cx.run_until_parked();
        janela.read_with(cx, |janela, cx| {
            let formulario = do_ambiente(janela).expect("formulário de ambiente");
            (formulario.nome.read(cx).texto().to_owned(), formulario.erro(cx))
        })
    }

    /// O título e a descrição do formulário de tarefa, e os avisos que os campos mostram.
    fn textos_e_avisos(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, String, ErrosTarefa) {
        cx.run_until_parked();
        janela.read_with(cx, |janela, cx| {
            let formulario = da_tarefa(janela).expect("formulário de tarefa");
            (formulario.titulo.read(cx).texto().to_owned(), formulario.descricao.read(cx).texto().to_owned(), formulario.erros(cx))
        })
    }

    /// O bot, o template e a prioridade marcados nas listas do formulário de tarefa.
    fn escolhas(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, Option<String>, i64) {
        cx.run_until_parked();
        janela.read_with(cx, |janela, _| {
            let formulario = da_tarefa(janela).expect("formulário de tarefa");
            (formulario.bot_id.clone(), formulario.template_id.clone(), formulario.prioridade)
        })
    }

    /// O item do bot na lista do formulário de tarefa, que segue a ordem da lateral.
    fn item_do_bot(janela: &Entity<Janela>, cx: &mut VisualTestContext, bot: &Bot) -> &'static str {
        cx.run_until_parked();
        let indice =
            janela.read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.bots.iter().position(|outro| outro.id == bot.id)));
        ["tarefa-bot-0", "tarefa-bot-1"][indice.expect("o bot na lista")]
    }

    fn sem_formulario(janela: &Janela) -> bool {
        formulario(janela).is_none()
    }

    fn ambientes_no_servidor(credencial: &Credencial) -> Vec<Ambiente> {
        Api::new().listar_ambientes(credencial).expect("ambientes no servidor").ambientes
    }

    /// As tarefas do ambiente no servidor, com as arquivadas.
    fn tarefas_no_servidor(credencial: &Credencial, ambiente: &Ambiente) -> Vec<Tarefa> {
        Api::new().listar_tarefas(credencial, &ambiente.id, true).expect("tarefas no servidor").tarefas
    }

    fn tarefa_no_servidor(credencial: &Credencial, tarefa: &Tarefa) -> Tarefa {
        Api::new().obter_tarefa(credencial, &tarefa.id).expect("tarefa no servidor")
    }

    /// Uma tarefa criada por outro aparelho, no Backlog, já conhecida do app.
    fn criar_tarefa_pela_api(
        cx: &mut VisualTestContext,
        janela: &Entity<Janela>,
        credencial: &Credencial,
        (ambiente, bot): (&Ambiente, &Bot),
        titulo: &str,
    ) -> Tarefa {
        let entrada = TarefaEntrada { bot_id: bot.id.clone(), template_id: None, titulo: titulo.into(), descricao: None, prioridade: None };
        let tarefa: Tarefa = enviar_direto(credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);
        esperar(cx, janela, "a tarefa no Backlog", |janela| coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Backlog));
        tarefa
    }

    const SEM_NOME: &str = "Informe um nome com até 60 caracteres.";
    const SEM_TITULO: &str = "Informe um título com até 120 caracteres.";

    #[gpui::test]
    fn o_formulario_de_ambiente_cria_renomeia_e_apaga_no_servidor(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let credencial = guardada.credencial();
        esperar(&mut cx, &janela, "a foto do quadro, sem ambiente", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta && sessao.quadro.suporte() == Suporte::Sim)
        });

        clicar(&mut cx, "novo-ambiente");
        assert!(na_tela(&mut cx, "salvar-ambiente") && na_tela(&mut cx, "cancelar-ambiente"));
        // Só o ambiente que existe pode ser apagado; e a conversa saiu da área central.
        assert!(!na_tela(&mut cx, "apagar-ambiente") && !na_tela(&mut cx, "enviar"));
        assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), None));
        assert!(!na_tela(&mut cx, "aviso-do-nome"));

        // Sem nome, o aviso aparece no campo e nada sai do app.
        clicar(&mut cx, "salvar-ambiente");
        assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), Some(SEM_NOME.into())));
        assert!(na_tela(&mut cx, "aviso-do-nome"));
        janela.read_with(&cx, |janela, _| {
            assert!(do_ambiente(janela).is_some_and(|formulario| formulario.pedido.is_none()));
            assert_eq!(aviso_do_quadro(janela), None);
        });
        // Dali em diante o aviso acompanha o campo, sem novo clique: sai quando o nome vale e volta quando deixa de valer.
        cx.simulate_input("Loja");
        assert_eq!(nome_e_aviso(&janela, &mut cx), ("Loja".into(), None));
        assert!(!na_tela(&mut cx, "aviso-do-nome"));
        cx.simulate_keystrokes(&"backspace ".repeat(4));
        assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), Some(SEM_NOME.into())));
        assert!(na_tela(&mut cx, "aviso-do-nome"));

        // "Cancelar" fecha sem mandar nada, e o teclado volta ao campo de mensagem.
        cx.simulate_input("Não vai ficar");
        clicar(&mut cx, "cancelar-ambiente");
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "salvar-ambiente"));
        cx.simulate_input("oi");
        assert_eq!(texto_do_campo(&janela, &mut cx), "oi");
        assert!(ambientes_no_servidor(&credencial).is_empty());

        // O formulário abre vazio de novo. O ambiente criado abre o quadro dele, com o nome sem os espaços das pontas.
        clicar(&mut cx, "novo-ambiente");
        assert_eq!(nome_e_aviso(&janela, &mut cx), (String::new(), None));
        cx.simulate_input("  Loja  ");
        clicar(&mut cx, "salvar-ambiente");
        esperar(&mut cx, &janela, "o quadro do ambiente novo", |janela| no_quadro(janela).is_some() && sem_formulario(janela));
        let criados = ambientes_no_servidor(&credencial);
        assert_eq!(criados.iter().map(|ambiente| ambiente.nome.as_str()).collect::<Vec<_>>(), ["Loja"]);
        janela.read_with(&cx, |janela, _| {
            assert_eq!((no_quadro(janela), ambientes_conhecidos(janela)), (Some(criados[0].id.as_str()), 1));
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "ambiente-1"));

        // "Renomear" abre o mesmo formulário com o nome; salvar sem mudar só fecha.
        clicar(&mut cx, "renomear-ambiente");
        assert!(na_tela(&mut cx, "apagar-ambiente") && !na_tela(&mut cx, "coluna-backlog"));
        assert_eq!(nome_e_aviso(&janela, &mut cx), ("Loja".into(), None));
        clicar(&mut cx, "salvar-ambiente");
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela) && no_quadro(janela).is_some()));
        assert_eq!(ambientes_no_servidor(&credencial), criados, "nada mudou: nenhum pedido saiu");

        // Enter no nome salva, e a pessoa continua no quadro do ambiente.
        clicar(&mut cx, "renomear-ambiente");
        cx.simulate_keystrokes(&"backspace ".repeat(4));
        cx.simulate_input("Site");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "o ambiente renomeado", |janela| {
            sem_formulario(janela) && aberta(janela).is_some_and(|sessao| sessao.quadro.ambientes()[0].nome == "Site")
        });
        let renomeados = ambientes_no_servidor(&credencial);
        assert_eq!((renomeados.len(), renomeados[0].id.as_str(), renomeados[0].nome.as_str()), (1, criados[0].id.as_str(), "Site"));
        janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(criados[0].id.as_str())));
        assert!(na_tela(&mut cx, "coluna-backlog"));

        // "Apagar ambiente" apaga no servidor e volta à conversa, sem o aviso de quem foi apagado por outro aparelho.
        clicar(&mut cx, "renomear-ambiente");
        clicar(&mut cx, "apagar-ambiente");
        esperar(&mut cx, &janela, "de volta à conversa, sem o ambiente", |janela| {
            no_quadro(janela).is_none() && sem_formulario(janela) && ambientes_conhecidos(janela) == 0
        });
        assert!(ambientes_no_servidor(&credencial).is_empty());
        // O evento do ambiente apagado já passou quando o de um ambiente novo chega: nem ele trouxe aviso.
        let _: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Outro".into() });
        esperar(&mut cx, &janela, "o ambiente de outro aparelho", |janela| ambientes_conhecidos(janela) == 1);
        janela.read_with(&cx, |janela, _| assert_eq!((aviso_da_sessao(janela), aviso_do_quadro(janela)), (None, None)));
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "aviso-da-sessao"));
        cx.simulate_input("!");
        assert_eq!(texto_do_campo(&janela, &mut cx), "oi!");
    }

    #[gpui::test]
    fn apagar_um_ambiente_com_tarefas_vira_frase_e_esc_fecha_o_formulario(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let _tarefa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Conferir");

        clicar(&mut cx, "renomear-ambiente");
        assert!(!na_tela(&mut cx, "aviso-do-quadro"));
        clicar(&mut cx, "apagar-ambiente");
        esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                aviso_do_quadro(janela).as_deref(),
                Some("Só um ambiente sem tarefas pode ser apagado, e as arquivadas também contam.")
            );
            // O formulário fica, pronto para outro pedido, e o quadro continua o do ambiente.
            assert!(do_ambiente(janela).is_some_and(|formulario| formulario.pedido.is_none()));
            assert_eq!((no_quadro(janela), aviso_da_sessao(janela)), (Some(ambiente.id.as_str()), None));
        });
        assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "apagar-ambiente"));
        assert_eq!(ambientes_no_servidor(&credencial).len(), 1);

        // Esc fecha o formulário e leva a frase junto: de volta às colunas.
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| {
            assert!(sem_formulario(janela));
            assert_eq!((no_quadro(janela), aviso_do_quadro(janela)), (Some(ambiente.id.as_str()), None));
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "tarefa-backlog-0") && !na_tela(&mut cx, "aviso-do-quadro"));
    }

    #[gpui::test]
    fn o_formulario_de_tarefa_avisa_no_campo_e_cria_a_tarefa_com_o_que_foi_marcado_nas_listas(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let segundo = criar_bot_pela_api(&guardada, "Vigia");
        esperar(&mut cx, &janela, "o segundo bot e os templates de fábrica", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2 && sessao.quadro.templates().len() == 3)
        });
        let templates: Vec<String> = janela.read_with(&cx, |janela, _| {
            aberta(janela).expect("sessão").quadro.templates().iter().map(|template| template.id.clone()).collect()
        });
        let sem_titulo = ErrosTarefa { titulo: Some(SEM_TITULO.into()), ..ErrosTarefa::default() };

        clicar(&mut cx, "nova-tarefa");
        assert!(na_tela(&mut cx, "salvar-tarefa") && na_tela(&mut cx, "cancelar-tarefa") && !na_tela(&mut cx, "coluna-backlog"));
        // O formulário abre com o bot selecionado na lateral, sem template e na prioridade normal.
        assert_eq!(escolhas(&janela, &mut cx), (bot.id.clone(), None, 1));
        assert_eq!(textos_e_avisos(&janela, &mut cx), (String::new(), String::new(), ErrosTarefa::default()));
        assert!(!na_tela(&mut cx, "aviso-do-titulo"));

        // Sem título, o aviso aparece no campo e nada sai do app.
        clicar(&mut cx, "salvar-tarefa");
        assert_eq!(textos_e_avisos(&janela, &mut cx).2, sem_titulo);
        assert!(na_tela(&mut cx, "aviso-do-titulo") && !na_tela(&mut cx, "aviso-da-descricao") && !na_tela(&mut cx, "aviso-do-bot"));
        janela.read_with(&cx, |janela, _| {
            assert!(da_tarefa(janela).is_some_and(|formulario| !formulario.ocupado));
            assert_eq!(aviso_do_quadro(janela), None);
        });
        assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());
        // Dali em diante o aviso acompanha o campo, sem novo clique.
        cx.simulate_input("Conferir");
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
        assert!(!na_tela(&mut cx, "aviso-do-titulo"));
        cx.simulate_keystrokes(&"backspace ".repeat(8));
        assert_eq!(textos_e_avisos(&janela, &mut cx), (String::new(), String::new(), sem_titulo));
        assert!(na_tela(&mut cx, "aviso-do-titulo"));

        // Tab leva à descrição, onde Enter quebra a linha em vez de salvar; Shift+Tab volta ao título.
        cx.simulate_input("Conferir o estoque");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("linha um");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("linha dois");
        cx.simulate_keystrokes("shift-tab");
        cx.simulate_input("!");
        assert_eq!(
            textos_e_avisos(&janela, &mut cx),
            ("Conferir o estoque!".into(), "linha um\nlinha dois".into(), ErrosTarefa::default())
        );
        assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

        // As listas: os dois bots, o "Sem template" e os três templates, as quatro prioridades.
        for item in [
            "tarefa-bot-0",
            "tarefa-bot-1",
            "tarefa-template-0",
            "tarefa-template-1",
            "tarefa-template-2",
            "tarefa-template-3",
            "tarefa-prioridade-0",
            "tarefa-prioridade-1",
            "tarefa-prioridade-2",
            "tarefa-prioridade-3",
        ] {
            assert!(na_tela(&mut cx, item), "falta na lista: {item}");
        }
        assert!(!na_tela(&mut cx, "tarefa-bot-2") && !na_tela(&mut cx, "tarefa-template-4") && !na_tela(&mut cx, "tarefa-prioridade-4"));
        assert!(!na_tela(&mut cx, "tarefa-sem-bot") && !na_tela(&mut cx, "tarefa-bot-travado"));
        let (do_primeiro, do_segundo) = (item_do_bot(&janela, &mut cx, &bot), item_do_bot(&janela, &mut cx, &segundo));
        for (item, escolhido) in [(do_segundo, &segundo), (do_primeiro, &bot), (do_segundo, &segundo)] {
            clicar(&mut cx, item);
            assert_eq!(escolhas(&janela, &mut cx).0, escolhido.id);
        }
        for (item, template) in
            [("tarefa-template-1", Some(0)), ("tarefa-template-3", Some(2)), ("tarefa-template-0", None), ("tarefa-template-2", Some(1))]
        {
            clicar(&mut cx, item);
            assert_eq!(escolhas(&janela, &mut cx).1, template.map(|indice: usize| templates[indice].clone()));
        }
        for (item, prioridade) in
            [("tarefa-prioridade-0", 0), ("tarefa-prioridade-1", 1), ("tarefa-prioridade-2", 2), ("tarefa-prioridade-3", 3)]
        {
            clicar(&mut cx, item);
            assert_eq!(escolhas(&janela, &mut cx).2, prioridade);
        }

        clicar(&mut cx, "salvar-tarefa");
        esperar(&mut cx, &janela, "a tarefa criada, no Backlog", |janela| {
            sem_formulario(janela)
                && aberta(janela).is_some_and(|sessao| sessao.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).len() == 1)
        });
        let criadas = tarefas_no_servidor(&credencial, &ambiente);
        assert_eq!(criadas.len(), 1);
        let criada = &criadas[0];
        assert_eq!((criada.titulo.as_str(), criada.descricao.as_str()), ("Conferir o estoque!", "linha um\nlinha dois"));
        assert_eq!((criada.bot_id.as_str(), criada.template_id.as_deref()), (segundo.id.as_str(), Some(templates[1].as_str())));
        assert_eq!((criada.prioridade, criada.coluna, criada.tentativas), (3, ColunaDaTarefa::Backlog, 0));
        janela.read_with(&cx, |janela, _| assert_eq!(coluna_no_app(janela, &criada.id), Some(ColunaDaTarefa::Backlog)));
        assert!(na_tela(&mut cx, "tarefa-backlog-0") && na_tela(&mut cx, "acao-backlog-0") && !na_tela(&mut cx, "salvar-tarefa"));

        // "Cancelar" fecha sem mandar nada.
        clicar(&mut cx, "nova-tarefa");
        cx.simulate_input("Não vai ficar");
        clicar(&mut cx, "cancelar-tarefa");
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
        assert!(na_tela(&mut cx, "coluna-backlog"));
        assert_eq!(tarefas_no_servidor(&credencial, &ambiente), criadas);

        // O formulário abre limpo de novo, e Enter no título salva, com o que as listas tinham de padrão.
        clicar(&mut cx, "nova-tarefa");
        assert_eq!(escolhas(&janela, &mut cx), (bot.id.clone(), None, 1));
        assert_eq!(textos_e_avisos(&janela, &mut cx), (String::new(), String::new(), ErrosTarefa::default()));
        cx.simulate_input("Pelo teclado");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "a segunda tarefa criada", |janela| {
            sem_formulario(janela)
                && aberta(janela).is_some_and(|sessao| sessao.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).len() == 2)
        });
        let todas = tarefas_no_servidor(&credencial, &ambiente);
        let pelo_teclado = todas.iter().find(|tarefa| tarefa.titulo == "Pelo teclado").expect("a tarefa criada pelo teclado");
        assert_eq!(todas.len(), 2);
        assert_eq!((pelo_teclado.bot_id.as_str(), pelo_teclado.template_id.as_deref()), (bot.id.as_str(), None));
        assert_eq!((pelo_teclado.descricao.as_str(), pelo_teclado.prioridade), ("", 1));
    }

    #[gpui::test]
    fn o_titulo_com_emojis_para_no_limite_contado_em_caracteres_e_o_servidor_guarda_todos(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        clicar(&mut cx, "nova-tarefa");
        // Cada foguete ocupa duas unidades no texto e conta um caractere, como no contrato: cabem 120, e o 121º não entra.
        for _ in 0..=limites::TITULO_TAREFA {
            cx.simulate_input("🚀");
        }
        let no_limite = "🚀".repeat(limites::TITULO_TAREFA);
        assert_eq!(textos_e_avisos(&janela, &mut cx), (no_limite.clone(), String::new(), ErrosTarefa::default()));

        clicar(&mut cx, "salvar-tarefa");
        esperar(&mut cx, &janela, "a tarefa criada", sem_formulario);
        let criadas = tarefas_no_servidor(&credencial, &ambiente);
        assert_eq!(criadas.iter().map(|tarefa| tarefa.titulo.as_str()).collect::<Vec<_>>(), [no_limite.as_str()]);
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
    }

    #[gpui::test]
    fn o_botao_do_cartao_de_cada_coluna_muda_a_tarefa_no_servidor(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let no_servidor = |tarefa: &Tarefa| tarefa_no_servidor(&credencial, tarefa);

        // Backlog, "Pôr na fila": com o bot livre, a tarefa começa na hora e para no pedido de aprovação.
        let primeira = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "!comando ls -la");
        assert!(na_tela(&mut cx, "acao-backlog-0") && !na_tela(&mut cx, "acao-rodando-0"));
        clicar(&mut cx, "acao-backlog-0");
        esperar_fora(&mut cx, "a primeira tarefa rodando, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Rodando);
        esperar(&mut cx, &janela, "a primeira tarefa à espera da pessoa", |janela| {
            selo_no_app(janela, &primeira.id) == Some(Selo::EsperaAprovacao)
                && aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&primeira.id))
        });
        assert!(na_tela(&mut cx, "acao-rodando-0") && !na_tela(&mut cx, "acao-backlog-0"));

        // Com o bot ocupado, a segunda tarefa posta na fila espera em Pronta.
        let segunda = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Segunda");
        clicar(&mut cx, "acao-backlog-0");
        esperar_fora(&mut cx, "a segunda tarefa na fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Pronta);
        esperar(&mut cx, &janela, "a segunda tarefa em Pronta", |janela| {
            coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Pronta)
        });

        // Pronta, "Tirar da fila": de volta ao Backlog.
        clicar(&mut cx, "acao-pronta-0");
        esperar_fora(&mut cx, "a segunda tarefa fora da fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Backlog);
        esperar(&mut cx, &janela, "a segunda tarefa no Backlog", |janela| {
            coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Backlog)
        });
        assert!(!na_tela(&mut cx, "acao-pronta-0"));

        // Rodando, "Parar": a tarefa vai a Falhou, com o desfecho.
        clicar(&mut cx, "acao-rodando-0");
        esperar_fora(&mut cx, "a primeira tarefa parada, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Falhou);
        esperar(&mut cx, &janela, "a primeira tarefa em Falhou", |janela| {
            coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Falhou)
        });
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(selo_no_app(janela, &primeira.id), Some(Selo::Desfecho("parada".into())));
            assert!(!sessao.quadro.parando(&primeira.id) && !sessao.quadro.em_curso(&primeira.id));
            assert_eq!(aviso_do_quadro(janela), None);
        });

        // Falhou, "Mandar de novo": outra tentativa, que outro aparelho aprova até o fim.
        clicar(&mut cx, "acao-falhou-0");
        esperar_fora(&mut cx, "a segunda tentativa, no servidor", || no_servidor(&primeira).tentativas == 2);
        esperar_fora(&mut cx, "a primeira tarefa concluída, no servidor", || {
            for pedido in Api::new().listar_aprovacoes(&credencial).expect("pedidos pendentes").aprovacoes {
                // O pedido pode ter sido resolvido entre a lista e a decisão.
                let _ =
                    Api::new().decidir_aprovacao(&credencial, &pedido.id, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar });
            }
            no_servidor(&primeira).coluna == ColunaDaTarefa::Concluida
        });
        esperar(&mut cx, &janela, "a primeira tarefa em Concluída", |janela| {
            coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Concluida)
        });

        // Concluída, "Arquivar": a tarefa sai do quadro e fica arquivada no servidor.
        clicar(&mut cx, "acao-concluida-0");
        esperar_fora(&mut cx, "a primeira tarefa arquivada, no servidor", || no_servidor(&primeira).arquivada_em.is_some());
        esperar(&mut cx, &janela, "a primeira tarefa fora do quadro", |janela| coluna_no_app(janela, &primeira.id).is_none());
        assert!(!na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "acao-concluida-0"));
        // A outra tarefa ficou onde a pessoa a deixou.
        assert_eq!(no_servidor(&segunda).coluna, ColunaDaTarefa::Backlog);
        assert!(na_tela(&mut cx, "acao-backlog-0"));
    }

    #[gpui::test]
    fn a_edicao_manda_so_o_que_mudou_e_o_bot_da_tarefa_que_ja_rodou_fica_travado(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let segundo = criar_bot_pela_api(&guardada, "Vigia");
        esperar(&mut cx, &janela, "o segundo bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 2));
        let nova = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Conferir");
        // O cartão não tem botão de editar: quem edita é a tarefa aberta. O caminho é o que o
        // botão dela chama.
        let editar = |cx: &mut VisualTestContext, tarefa: &Tarefa| {
            janela.update(cx, |janela, cx| janela.agir_na_tarefa(&tarefa.id, Acao::Editar, cx));
            cx.run_until_parked();
        };

        editar(&mut cx, &nova);
        assert!(na_tela(&mut cx, "salvar-tarefa") && na_tela(&mut cx, "tarefa-bot-0") && na_tela(&mut cx, "tarefa-bot-1"));
        assert!(!na_tela(&mut cx, "tarefa-bot-travado"));
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
        assert_eq!(escolhas(&janela, &mut cx), (bot.id.clone(), None, 1));
        // Salvar sem mudar nada só fecha.
        clicar(&mut cx, "salvar-tarefa");
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
        assert_eq!(tarefa_no_servidor(&credencial, &nova), nova, "nada mudou: nenhum pedido saiu");

        // O teclado cai no fim do título; o bot e a prioridade vêm das listas.
        editar(&mut cx, &nova);
        cx.simulate_input(" o estoque");
        let do_segundo = item_do_bot(&janela, &mut cx, &segundo);
        clicar(&mut cx, do_segundo);
        clicar(&mut cx, "tarefa-prioridade-2");
        clicar(&mut cx, "salvar-tarefa");
        esperar(&mut cx, &janela, "a tarefa editada", |janela| {
            sem_formulario(janela)
                && aberta(janela)
                    .and_then(|sessao| sessao.quadro.tarefa(&nova.id))
                    .is_some_and(|tarefa| tarefa.titulo == "Conferir o estoque")
        });
        let editada = tarefa_no_servidor(&credencial, &nova);
        assert_eq!((editada.titulo.as_str(), editada.bot_id.as_str(), editada.prioridade), ("Conferir o estoque", segundo.id.as_str(), 2));
        assert_eq!((editada.descricao.as_str(), editada.template_id.as_deref(), editada.coluna), ("", None, ColunaDaTarefa::Backlog));
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&nova.id))));

        // A tarefa que está rodando não se edita: o formulário nem abre.
        let rodou = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando ls -la", None);
        esperar(&mut cx, &janela, "a tarefa rodando", |janela| coluna_no_app(janela, &rodou.id) == Some(ColunaDaTarefa::Rodando));
        editar(&mut cx, &rodou);
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));

        // Parada, ela já rodou uma vez: o formulário mostra o bot sem lista, e ele não muda.
        Api::new().parar_tarefa(&credencial, &rodou.id).expect("parar de outro aparelho");
        esperar(&mut cx, &janela, "a tarefa em Falhou", |janela| coluna_no_app(janela, &rodou.id) == Some(ColunaDaTarefa::Falhou));
        editar(&mut cx, &rodou);
        assert!(na_tela(&mut cx, "tarefa-bot-travado") && !na_tela(&mut cx, "tarefa-bot-0") && !na_tela(&mut cx, "tarefa-bot-1"));
        janela.update(&mut cx, |janela, cx| janela.escolher_bot_da_tarefa(&segundo.id, cx));
        assert_eq!(escolhas(&janela, &mut cx).0, bot.id);
        cx.simulate_input(" de novo");
        clicar(&mut cx, "salvar-tarefa");
        esperar(&mut cx, &janela, "a tarefa que falhou, editada", |janela| {
            sem_formulario(janela)
                && aberta(janela)
                    .and_then(|sessao| sessao.quadro.tarefa(&rodou.id))
                    .is_some_and(|tarefa| tarefa.titulo == "!comando ls -la de novo")
        });
        let depois = tarefa_no_servidor(&credencial, &rodou);
        assert_eq!((depois.titulo.as_str(), depois.bot_id.as_str()), ("!comando ls -la de novo", bot.id.as_str()));
        assert_eq!((depois.coluna, depois.tentativas), (ColunaDaTarefa::Falhou, 1));
    }

    #[gpui::test]
    fn esc_fecha_uma_camada_de_cada_vez_e_tab_passa_pelos_campos_do_formulario(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let por_cima = |janela: &Janela| {
            let sessao = aberta(janela).expect("sessão");
            (sessao.motores.is_some(), sessao.formulario.is_some(), sessao.formulario_do_quadro.is_some())
        };
        // O bot selecionado tem um pedido pendente: o cartão dele fica na conversa, fora do percurso do Tab do formulário.
        Api::new().enviar_turno(&credencial, &bot.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
        esperar(&mut cx, &janela, "o pedido pendente do bot", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);

        // O teclado cai no título; Tab vai à descrição e volta ao título, e Shift+Tab faz o caminho contrário.
        clicar(&mut cx, "nova-tarefa");
        cx.simulate_input("a");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("b");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("c");
        cx.simulate_keystrokes("shift-tab");
        cx.simulate_input("d");
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("ac".into(), "bd".into(), ErrosTarefa::default()));
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);

        // A tela "Motores" abre por cima do formulário; Esc a fecha, e o teclado volta ao título.
        clicar(&mut cx, "motores");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (true, false, true)));
        assert!(!na_tela(&mut cx, "salvar-tarefa"));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
        assert!(na_tela(&mut cx, "salvar-tarefa"));
        cx.simulate_input("e");
        assert_eq!(textos_e_avisos(&janela, &mut cx).0, "ace");

        // O formulário de bot também: Esc fecha só ele.
        clicar(&mut cx, "novo-bot");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, true, true)));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
        cx.simulate_input("f");
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("acef".into(), "bd".into(), ErrosTarefa::default()));

        // Esc no formulário do quadro volta às colunas, sem salvar, com o teclado na janela.
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| {
            assert_eq!(por_cima(janela), (false, false, false));
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "salvar-tarefa"));
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
        assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

        // O clique num bot fecha o formulário do quadro e volta à conversa dele.
        clicar(&mut cx, "renomear-ambiente");
        assert!(na_tela(&mut cx, "salvar-ambiente"));
        clicar(&mut cx, "bot-0");
        janela.read_with(&cx, |janela, _| {
            assert_eq!(por_cima(janela), (false, false, false));
            assert_eq!(no_quadro(janela), None);
        });
        // O cartão do pedido está na conversa, e o teclado, no campo de mensagem.
        assert!(na_tela(&mut cx, "aprovar") && teclado_no_campo_de_mensagem(&janela, &mut cx));

        // Aberto da conversa, o formulário de ambiente fecha com Esc de volta ao campo de mensagem.
        clicar(&mut cx, "novo-ambiente");
        assert!(na_tela(&mut cx, "salvar-ambiente") && !na_tela(&mut cx, "aprovar") && !teclado_no_campo_de_mensagem(&janela, &mut cx));
        // Daqui o cartão do pedido também não está na tela: o Tab não sai do nome para os botões dele.
        cx.simulate_input("x");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("y");
        assert_eq!(nome_e_aviso(&janela, &mut cx).0, "xy");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        // E o teclado volta ao nome, não ao campo de mensagem, quando a tela "Motores" fecha por cima dele.
        clicar(&mut cx, "motores");
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
        assert!(!teclado_no_campo_de_mensagem(&janela, &mut cx));
        cx.simulate_input("z");
        assert_eq!(nome_e_aviso(&janela, &mut cx).0, "xyz");
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, false)));
        assert!(na_tela(&mut cx, "aprovar") && teclado_no_campo_de_mensagem(&janela, &mut cx));

        // O clique num ambiente fecha o formulário e abre o quadro dele.
        clicar(&mut cx, "novo-ambiente");
        clicar(&mut cx, "ambiente-0");
        janela.read_with(&cx, |janela, _| {
            assert_eq!(por_cima(janela), (false, false, false));
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        });

        // Abrir um formulário do quadro tira da frente a tela "Motores" e o formulário de bot.
        clicar(&mut cx, "motores");
        clicar(&mut cx, "novo-ambiente");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
        assert!(na_tela(&mut cx, "salvar-ambiente"));
        clicar(&mut cx, "novo-bot");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, true, true)));
        assert!(!na_tela(&mut cx, "salvar-ambiente"));
        clicar(&mut cx, "novo-ambiente");
        janela.read_with(&cx, |janela, _| assert_eq!(por_cima(janela), (false, false, true)));
        assert!(na_tela(&mut cx, "salvar-ambiente"));
        cx.simulate_keystrokes("escape");

        // Ninguém decidiu o pedido nem criou nada no meio do caminho.
        janela.read_with(&cx, |janela, _| {
            assert!(aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&bot.id) && sessao.decidindo.is_empty()));
        });
        assert_eq!(ambientes_no_servidor(&credencial).len(), 1);
    }

    #[gpui::test]
    fn sem_bot_nenhum_o_formulario_de_tarefa_manda_criar_um_bot_e_nao_salva(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let credencial = guardada.credencial();
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "sessão conectada, com a foto do quadro", |janela| {
            aberta(janela).is_some_and(|sessao| {
                sessao.conexao == Some(Conexao::Conectada)
                    && sessao.carga_do_quadro == Carga::Pronta
                    && sessao.quadro.suporte() == Suporte::Sim
            })
        });

        // O ambiente se cria sem bot nenhum.
        clicar(&mut cx, "novo-ambiente");
        cx.simulate_input("Loja");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "o quadro do ambiente novo", |janela| no_quadro(janela).is_some() && sem_formulario(janela));
        let ambiente = ambientes_no_servidor(&credencial).remove(0);

        clicar(&mut cx, "nova-tarefa");
        assert!(na_tela(&mut cx, "tarefa-sem-bot") && !na_tela(&mut cx, "tarefa-bot-0") && !na_tela(&mut cx, "tarefa-bot-travado"));
        cx.simulate_input("Conferir");
        clicar(&mut cx, "salvar-tarefa");
        let sem_bot = ErrosTarefa { bot: Some("Escolha um bot da lista.".into()), ..ErrosTarefa::default() };
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), sem_bot));
        janela.read_with(&cx, |janela, _| assert!(da_tarefa(janela).is_some_and(|formulario| !formulario.ocupado)));
        // A frase da lista já diz o que fazer: o aviso do campo não a repete.
        assert!(na_tela(&mut cx, "salvar-tarefa") && na_tela(&mut cx, "tarefa-sem-bot") && !na_tela(&mut cx, "aviso-do-bot"));
        assert!(tarefas_no_servidor(&credencial, &ambiente).is_empty());

        // O bot que outro aparelho cria entra na lista do formulário aberto, com o aviso de que falta escolher.
        let bot = criar_bot_pela_api(&guardada, "Scout");
        esperar(&mut cx, &janela, "o bot na lista", |janela| aberta(janela).is_some_and(|sessao| sessao.bots.len() == 1));
        assert!(na_tela(&mut cx, "tarefa-bot-0") && na_tela(&mut cx, "aviso-do-bot") && !na_tela(&mut cx, "tarefa-sem-bot"));
        clicar(&mut cx, "tarefa-bot-0");
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
        assert!(!na_tela(&mut cx, "aviso-do-bot"));
        clicar(&mut cx, "salvar-tarefa");
        esperar(&mut cx, &janela, "a tarefa criada", sem_formulario);
        let criadas = tarefas_no_servidor(&credencial, &ambiente);
        assert_eq!(criadas.len(), 1);
        assert_eq!((criadas[0].titulo.as_str(), criadas[0].bot_id.as_str()), ("Conferir", bot.id.as_str()));
    }

    #[gpui::test]
    fn sem_bot_selecionado_o_aviso_do_ambiente_apagado_em_outro_aparelho_tambem_aparece(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let servidor = ServidorDeTeste::subir();
        let guardada = parear_pela_api(&servidor, "Computador de teste");
        let credencial = guardada.credencial();
        let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
        clicar(&mut cx, "ambiente-0");
        janela.read_with(&cx, |janela, _| {
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
            assert!(aberta(janela).is_some_and(|sessao| sessao.selecionado.is_none() && sessao.bots.is_empty()));
        });
        assert!(!na_tela(&mut cx, "aviso-da-sessao"));

        Api::new().apagar_ambiente(&credencial, &ambiente.id).expect("apagar de outro aparelho");
        esperar(&mut cx, &janela, "de volta à área da conversa", |janela| no_quadro(janela).is_none());
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela).as_deref(), Some(AVISO_DE_AMBIENTE_APAGADO)));
        // Sem bot não há conversa, mas a pessoa fica sabendo por que o quadro sumiu.
        assert!(na_tela(&mut cx, "aviso-da-sessao") && !na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog"));
    }

    #[gpui::test]
    fn o_clique_no_aviso_do_sistema_fecha_o_formulario_do_quadro_e_leva_a_conversa(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
        clicar(&mut cx, "nova-tarefa");
        cx.simulate_input("Não vai ficar");

        cx.deactivate_window();
        Api::new().enviar_turno(&guardada.credencial(), &bot.id, &PedidoTurno { texto: "!comando ls".into() }).expect("turno");
        esperar(&mut cx, &janela, "pedido do bot conhecido", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tem_pendente(&bot.id))
        });
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

        // O cartão do pedido fica na conversa: o clique no aviso tira o formulário e o quadro da frente.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "a conversa do bot no lugar do formulário", |janela| {
            no_quadro(janela).is_none() && sem_formulario(janela)
        });
        assert!(na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "salvar-tarefa") && !na_tela(&mut cx, "coluna-backlog"));
    }

    // --- Contra o servidor de mentira ------------------------------------------------------

    const AMBIENTE_UM: &str = "ambienteambient1";
    const AMBIENTE_DOIS: &str = "ambienteambient2";
    const BOT_DE_MENTIRA: &str = "botbotbotbotbot1";
    const NAO_ENCONTRADO: &str = r#"{"erro":"nao_encontrado"}"#;

    fn ambiente_de_mentira(id: &str, nome: &str) -> String {
        format!(r#"{{"id":"{id}","nome":"{nome}","criadoEm":1,"atualizadoEm":1}}"#)
    }

    /// Uma tarefa do primeiro ambiente.
    fn tarefa_de_mentira(id: &str, coluna: &str) -> String {
        format!(
            r#"{{"id":"{id}","ambienteId":"{AMBIENTE_UM}","botId":"{BOT_DE_MENTIRA}","templateId":null,"titulo":"Conferir","descricao":"","prioridade":1,"coluna":"{coluna}","desfecho":null,"tentativas":1,"prontaEm":null,"arquivadaEm":null,"criadaEm":1,"atualizadaEm":1}}"#
        )
    }

    /// O fluxo de eventos que abre e fica aberto, sem contar nada.
    fn fluxo_parado() -> RespostaFalsa {
        RespostaFalsa::fluxo("id: p-1\nevent: ping\ndata: \n\n").segurando(Duration::from_secs(30))
    }

    /// Um servidor com um bot, em que o fluxo de eventos é o que `fluxo` disser e as rotas da foto
    /// do quadro respondem o que `quadro` disser, pelo caminho do pedido.
    fn servidor_com_quadro(
        fluxo: impl Fn() -> RespostaFalsa + Send + Sync + 'static,
        quadro: impl Fn(&str) -> RespostaFalsa + Send + Sync + 'static,
    ) -> ServidorFalso {
        servidor_com_pedidos(fluxo, quadro, |_, _| None)
    }

    /// O mesmo servidor, em que os pedidos que mudam o quadro, os que não são `GET`, respondem o
    /// que `pedidos` disser, pelo método e pelo caminho; com `None`, o pedido segue para as rotas de sempre.
    fn servidor_com_pedidos(
        fluxo: impl Fn() -> RespostaFalsa + Send + Sync + 'static,
        quadro: impl Fn(&str) -> RespostaFalsa + Send + Sync + 'static,
        pedidos: impl Fn(&str, &str) -> Option<RespostaFalsa> + Send + Sync + 'static,
    ) -> ServidorFalso {
        servidor_com_rotas(fluxo, quadro, move |metodo, caminho| if metodo == "GET" { None } else { pedidos(metodo, caminho) })
    }

    /// O mesmo servidor, em que qualquer pedido, também os `GET`, responde o que `rotas` disser,
    /// pelo método e pelo caminho, com a consulta; com `None`, o pedido segue para as rotas de sempre.
    fn servidor_com_rotas(
        fluxo: impl Fn() -> RespostaFalsa + Send + Sync + 'static,
        quadro: impl Fn(&str) -> RespostaFalsa + Send + Sync + 'static,
        rotas: impl Fn(&str, &str) -> Option<RespostaFalsa> + Send + Sync + 'static,
    ) -> ServidorFalso {
        ServidorFalso::subir(move |_, recebido| {
            let mut partes = recebido.linha.split(' ');
            let (metodo, caminho) = (partes.next().unwrap_or_default(), partes.next().unwrap_or_default());
            if let Some(resposta) = rotas(metodo, caminho) {
                return resposta;
            }
            if caminho.starts_with("/v1/eventos") {
                fluxo()
            } else if caminho.starts_with("/v1/ambientes") || caminho == "/v1/templates" || caminho == "/v1/esteira" {
                quadro(caminho)
            } else if caminho == "/v1/aprovacoes" {
                RespostaFalsa::json(200, r#"{"aprovacoes":[]}"#)
            } else if caminho.contains("/mensagens") {
                RespostaFalsa::json(200, r#"{"mensagens":[],"temMais":false}"#)
            } else if caminho == "/v1/bots" {
                RespostaFalsa::json(
                    200,
                    &format!(
                        r#"{{"bots":[{{"id":"{BOT_DE_MENTIRA}","nome":"Scout","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":false}}]}}"#
                    ),
                )
            } else {
                RespostaFalsa::json(404, NAO_ENCONTRADO)
            }
        })
    }

    /// A resposta de uma rota da foto: os ambientes, as tarefas do primeiro deles e a esteira.
    fn foto_de_mentira(caminho: &str, ambientes: &[String], tarefas: &[String], andando: bool) -> RespostaFalsa {
        let corpo = if caminho == "/v1/ambientes" {
            format!(r#"{{"ambientes":[{}]}}"#, ambientes.join(","))
        } else if caminho == format!("/v1/ambientes/{AMBIENTE_UM}/tarefas") {
            format!(r#"{{"tarefas":[{}]}}"#, tarefas.join(","))
        } else if caminho.ends_with("/tarefas") {
            r#"{"tarefas":[]}"#.to_owned()
        } else if caminho == "/v1/templates" {
            r#"{"templates":[]}"#.to_owned()
        } else {
            format!(r#"{{"andando":{andando}}}"#)
        };
        RespostaFalsa::json(200, &corpo)
    }

    #[gpui::test]
    fn servidor_anterior_ao_quadro_mostra_a_frase_sem_lista_e_sem_nova_busca(cx: &mut TestAppContext) {
        let fotos = Arc::new(AtomicUsize::new(0));
        let do_servidor = fotos.clone();
        let falso = servidor_com_quadro(fluxo_parado, move |_| {
            do_servidor.fetch_add(1, Ordering::SeqCst);
            RespostaFalsa::json(404, NAO_ENCONTRADO)
        });
        let (janela, mut cx) = abrir_no_falso(&falso, cx);
        let contadas = fotos.clone();
        // A busca da abertura e a do primeiro contato do fluxo de eventos.
        esperar(&mut cx, &janela, "as duas buscas respondidas pelo servidor anterior", move |janela| {
            aberta(janela).is_some_and(|sessao| sessao.quadro.suporte() == Suporte::ServidorAnterior)
                && contadas.load(Ordering::SeqCst) == 2
        });
        assert!(na_tela(&mut cx, "ambientes-servidor-anterior"));
        assert!(!na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "ambientes-sem-lista"));
        assert!(!na_tela(&mut cx, "buscar-quadro-de-novo"), "buscar de novo não muda nada: é o servidor que precisa ser atualizado");
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("o 404 do servidor não é recusa do token: a sessão continua");
            assert_eq!((sessao.carga_do_quadro, sessao._espera_do_quadro.is_some()), (Carga::Pronta, false));
            assert_eq!(sessao.aviso, None);
        });
        // Só a lista de ambientes foi pedida: o resto da foto nem sai.
        assert_eq!(fotos.load(Ordering::SeqCst), 2);
        // O resto do app segue como antes.
        assert!(na_tela(&mut cx, "enviar"));
    }

    /// Um servidor em que as primeiras `quedas` buscas da lista de ambientes caem no caminho e as
    /// seguintes trazem um ambiente. Devolve também quantas buscas chegaram.
    fn servidor_com_a_foto_caindo(quedas: usize) -> (ServidorFalso, Arc<AtomicUsize>) {
        let buscas = Arc::new(AtomicUsize::new(0));
        let do_servidor = buscas.clone();
        let falso = servidor_com_quadro(fluxo_parado, move |caminho| {
            if caminho == "/v1/ambientes" && do_servidor.fetch_add(1, Ordering::SeqCst) < quedas {
                return RespostaFalsa::html(502);
            }
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
        });
        (falso, buscas)
    }

    /// Abre a janela no servidor falso e espera as duas primeiras buscas da foto caírem: a da
    /// abertura e a do primeiro contato do fluxo de eventos, com a nova tentativa marcada.
    fn abrir_com_duas_fotos_caidas(
        falso: &ServidorFalso,
        buscas: &Arc<AtomicUsize>,
        cx: &mut TestAppContext,
    ) -> (Entity<Janela>, VisualTestContext) {
        cx.executor().allow_parking();
        let guardada = Sessao { servidor: falso.base.clone(), ..sessao_sem_servidor() };
        let (janela, mut cx) = abrir(&cofre_com(&guardada), cx);
        let contadas = buscas.clone();
        esperar(&mut cx, &janela, "as duas buscas caídas, com a nova tentativa marcada", move |janela| {
            aberta(janela).is_some_and(|sessao| {
                sessao.conexao == Some(Conexao::Conectada)
                    && sessao.carga_do_quadro == Carga::Falhou
                    && sessao._espera_do_quadro.is_some()
                    && contadas.load(Ordering::SeqCst) == 2
            })
        });
        assert!(na_tela(&mut cx, "ambientes-sem-lista") && na_tela(&mut cx, "buscar-quadro-de-novo"));
        assert!(!na_tela(&mut cx, "ambiente-0"));
        (janela, cx)
    }

    fn com_o_ambiente_na_lateral(janela: &Janela) -> bool {
        aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta) && ambientes_conhecidos(janela) == 1
    }

    #[gpui::test]
    fn buscar_de_novo_traz_os_ambientes_na_hora_depois_de_a_foto_cair(cx: &mut TestAppContext) {
        let (falso, buscas) = servidor_com_a_foto_caindo(2);
        let (janela, mut cx) = abrir_com_duas_fotos_caidas(&falso, &buscas, cx);

        // Sem o relógio andar: o botão pede a foto na hora.
        clicar(&mut cx, "buscar-quadro-de-novo");
        esperar(&mut cx, &janela, "o ambiente na lateral", com_o_ambiente_na_lateral);
        assert!(na_tela(&mut cx, "ambiente-0"));
        assert!(!na_tela(&mut cx, "ambientes-sem-lista") && !na_tela(&mut cx, "buscar-quadro-de-novo"));
        assert_eq!(buscas.load(Ordering::SeqCst), 3);
    }

    #[gpui::test]
    fn a_foto_que_caiu_duas_vezes_volta_sozinha(cx: &mut TestAppContext) {
        let (falso, buscas) = servidor_com_a_foto_caindo(2);
        let (janela, mut cx) = abrir_com_duas_fotos_caidas(&falso, &buscas, cx);

        // A tentativa marcada sai sozinha, com o fluxo de eventos aberto e sem reabrir o app.
        cx.executor().advance_clock(Duration::from_secs(30));
        esperar(&mut cx, &janela, "o ambiente na lateral", com_o_ambiente_na_lateral);
        assert!(na_tela(&mut cx, "ambiente-0") && !na_tela(&mut cx, "ambientes-sem-lista"));
        assert_eq!(buscas.load(Ordering::SeqCst), 3);
    }

    #[gpui::test]
    fn o_aviso_de_que_o_app_perdeu_eventos_faz_a_foto_do_quadro_ser_buscada_de_novo(cx: &mut TestAppContext) {
        // O fluxo abre, espera no portão e só então manda o `ressincronizar` do servidor.
        let portao = Portao::default();
        let do_fluxo = portao.clone();
        let (com_o_segundo, fotos) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        let (do_servidor, contadas_no_servidor) = (com_o_segundo.clone(), fotos.clone());
        let falso = servidor_com_quadro(
            move || {
                RespostaFalsa::fluxo(concat!(
                    "id: p-1\nevent: ping\ndata: \n\n",
                    "id: p-2\nevent: evento\ndata: {\"tipo\":\"ressincronizar\"}\n\n"
                ))
                .esperando_no_meio(&do_fluxo)
                .segurando(Duration::from_secs(30))
            },
            move |caminho| {
                let mut ambientes = vec![ambiente_de_mentira(AMBIENTE_UM, "Loja")];
                if caminho == "/v1/ambientes" {
                    // A resposta é decidida antes de a busca ser contada: quando o teste vê a
                    // contagem, as buscas contadas já não mudam.
                    if do_servidor.load(Ordering::SeqCst) {
                        ambientes.push(ambiente_de_mentira(AMBIENTE_DOIS, "Site"));
                    }
                    contadas_no_servidor.fetch_add(1, Ordering::SeqCst);
                }
                foto_de_mentira(caminho, &ambientes, &[], true)
            },
        );
        let (janela, mut cx) = abrir_no_falso(&falso, cx);
        let contadas = fotos.clone();
        // A foto da abertura e a do primeiro contato do fluxo de eventos.
        esperar(&mut cx, &janela, "as duas fotos da abertura, com um ambiente", move |janela| {
            com_o_ambiente_na_lateral(janela) && contadas.load(Ordering::SeqCst) == 2
        });

        // Outro aparelho cria um ambiente, e o evento dele se perde: o app só sabe pelo aviso.
        com_o_segundo.store(true, Ordering::SeqCst);
        portao.abrir();
        esperar(&mut cx, &janela, "o ambiente novo, pela foto refeita", |janela| ambientes_conhecidos(janela) == 2);
        assert!(na_tela(&mut cx, "ambiente-1"));
        assert_eq!(fotos.load(Ordering::SeqCst), 3);
    }

    #[gpui::test]
    fn com_a_fila_parada_o_quadro_avisa_e_a_revisao_aparece_quando_tem_tarefa(cx: &mut TestAppContext) {
        let falso = servidor_com_quadro(fluxo_parado, |caminho| {
            let tarefas = [tarefa_de_mentira("tarefatarefatar1", "revisao"), tarefa_de_mentira("tarefatarefatar2", "pronta")];
            foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, false)
        });
        let (janela, mut cx) = abrir_no_falso(&falso, cx);
        esperar(&mut cx, &janela, "o ambiente na lateral", com_o_ambiente_na_lateral);
        // Na lateral, nada de faixa: ela é do quadro.
        assert!(!na_tela(&mut cx, "esteira-parada"));

        clicar(&mut cx, "ambiente-0");
        assert!(na_tela(&mut cx, "esteira-parada"));
        for coluna in COLUNAS_DE_SEMPRE {
            assert!(na_tela(&mut cx, coluna), "falta a coluna: {coluna}");
        }
        assert!(na_tela(&mut cx, "coluna-revisao") && na_tela(&mut cx, "tarefa-revisao-0") && na_tela(&mut cx, "tarefa-pronta-0"));
        // A tarefa da fila conta na linha do ambiente.
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(sessao.quadro.andando(), Some(false));
            assert_eq!(sessao.quadro.resumo_do_ambiente(AMBIENTE_UM, &sessao.aprovacoes).rotulo().as_deref(), Some("1 na fila"));
        });
    }

    // --- Ações, contra o servidor de mentira -----------------------------------------------

    const TAREFA_UM: &str = "tarefatarefatar1";
    const TAREFA_DOIS: &str = "tarefatarefatar2";
    const TAREFA_TRES: &str = "tarefatarefatar3";
    const TEMPLATE_DE_MENTIRA: &str = "templatetemplat1";

    fn recusa_de_mentira(codigo: &str) -> RespostaFalsa {
        RespostaFalsa::json(409, &format!(r#"{{"erro":"{codigo}"}}"#))
    }

    /// Quantos pedidos chegaram ao servidor de mentira com a linha começando assim.
    fn chegaram(falso: &ServidorFalso, comeco: &str) -> usize {
        falso.pedidos().iter().filter(|pedido| pedido.linha.starts_with(comeco)).count()
    }

    /// Abre a janela no servidor falso e o quadro do primeiro ambiente dele.
    fn abrir_o_quadro_no_falso(falso: &ServidorFalso, cx: &mut TestAppContext) -> (Entity<Janela>, VisualTestContext) {
        let (janela, mut cx) = abrir_no_falso(falso, cx);
        esperar(&mut cx, &janela, "os ambientes na lateral", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.carga_do_quadro == Carga::Pronta) && ambientes_conhecidos(janela) > 0
        });
        clicar(&mut cx, "ambiente-0");
        janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(AMBIENTE_UM)));
        (janela, cx)
    }

    /// Tira ou põe, à mão, a marca de que um pedido do app sobre a tarefa está a caminho.
    fn marcar_pedido_a_caminho(janela: &Entity<Janela>, cx: &mut VisualTestContext, tarefa_id: &str, a_caminho: bool) {
        janela.update(cx, |janela, cx| {
            let Tela::Sessao(sessao) = &mut janela.tela else { panic!("sem sessão") };
            if a_caminho {
                assert!(sessao.quadro.comecar(tarefa_id));
            } else {
                sessao.quadro.terminar(tarefa_id);
            }
            cx.notify();
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn num_servidor_anterior_ao_quadro_nao_ha_onde_criar_ambiente(cx: &mut TestAppContext) {
        let falso = servidor_com_quadro(fluxo_parado, |_| RespostaFalsa::json(404, NAO_ENCONTRADO));
        let (janela, mut cx) = abrir_no_falso(&falso, cx);
        esperar(&mut cx, &janela, "a resposta do servidor anterior", |janela| {
            aberta(janela).is_some_and(|sessao| sessao.quadro.suporte() == Suporte::ServidorAnterior)
        });
        assert!(na_tela(&mut cx, "ambientes-servidor-anterior") && !na_tela(&mut cx, "novo-ambiente"));
        // Nem o caminho do botão abre o formulário.
        janela.update(&mut cx, |janela, cx| janela.abrir_formulario_de_ambiente(None, cx));
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
        assert!(na_tela(&mut cx, "enviar"));
    }

    #[gpui::test]
    fn a_recusa_do_servidor_vira_frase_no_quadro_em_que_aconteceu(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| {
                let ambientes = [ambiente_de_mentira(AMBIENTE_UM, "Loja"), ambiente_de_mentira(AMBIENTE_DOIS, "Site")];
                let tarefas = [tarefa_de_mentira(TAREFA_UM, "backlog"), tarefa_de_mentira(TAREFA_DOIS, "revisao")];
                foto_de_mentira(caminho, &ambientes, &tarefas, true)
            },
            // Outro aparelho já tirou a tarefa do Backlog, e o evento dele não chegou a este app.
            |_, caminho| caminho.ends_with("/mover").then(|| recusa_de_mentira("movimento_invalido")),
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        // Nada do que a pessoa faz tira uma tarefa da Revisão: o cartão de lá não tem botão.
        assert!(na_tela(&mut cx, "acao-backlog-0") && na_tela(&mut cx, "tarefa-revisao-0") && !na_tela(&mut cx, "acao-revisao-0"));
        assert!(!na_tela(&mut cx, "aviso-do-quadro"));

        clicar(&mut cx, "acao-backlog-0");
        esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_quadro(janela).as_deref(), Some("A tarefa já saiu dessa coluna."));
            // O botão volta a responder, a tarefa fica onde o app a conhece, e a sessão não é desfeita.
            assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM)));
            assert_eq!((coluna_no_app(janela, TAREFA_UM), aviso_da_sessao(janela)), (Some(ColunaDaTarefa::Backlog), None));
        });
        assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "acao-backlog-0"));
        assert_eq!(chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/mover ")), 1);

        // A frase é do quadro em que o pedido saiu: o de outro ambiente abre sem ela.
        clicar(&mut cx, "ambiente-1");
        janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), aviso_do_quadro(janela)), (Some(AMBIENTE_DOIS), None)));
        assert!(!na_tela(&mut cx, "aviso-do-quadro"));

        // A recusa que volta depois de a pessoa trocar de quadro também não aparece no outro.
        clicar(&mut cx, "ambiente-0");
        let credencial = janela.read_with(&cx, |janela, _| aberta(janela).expect("sessão").credencial.clone());
        janela.update(&mut cx, |janela, cx| {
            janela.agir_na_tarefa(TAREFA_UM, Acao::PorNaFila, cx);
            janela.abrir_quadro(&credencial, AMBIENTE_DOIS.into(), cx);
        });
        esperar_fora(&mut cx, "o segundo pedido no servidor", || chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/mover ")) == 2);
        esperar(&mut cx, &janela, "a resposta do segundo pedido", |janela| {
            aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM))
        });
        janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), aviso_do_quadro(janela)), (Some(AMBIENTE_DOIS), None)));
        assert!(!na_tela(&mut cx, "aviso-do-quadro"));
    }

    const RECUSA_DO_TOKEN: &str = r#"{"erro":"nao_autenticado"}"#;

    #[gpui::test]
    fn a_recusa_do_token_num_botao_do_quadro_desfaz_o_pareamento(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| {
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "backlog")], true)
            },
            |_, caminho| caminho.ends_with("/mover").then(|| RespostaFalsa::json(401, RECUSA_DO_TOKEN)),
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "acao-backlog-0");
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
        assert_eq!(chegaram(&falso, "POST /v1/tarefas/"), 1);
    }

    #[gpui::test]
    fn a_recusa_do_token_num_formulario_do_quadro_desfaz_o_pareamento(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
            |metodo, caminho| (metodo == "POST" && caminho == "/v1/ambientes").then(|| RespostaFalsa::json(401, RECUSA_DO_TOKEN)),
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "novo-ambiente");
        cx.simulate_input("Site");
        clicar(&mut cx, "salvar-ambiente");
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
        assert_eq!(chegaram(&falso, "POST /v1/ambientes "), 1);
    }

    #[gpui::test]
    fn com_um_pedido_a_caminho_sobre_a_tarefa_o_segundo_nao_sai_e_o_parar_aceito_vira_parando(cx: &mut TestAppContext) {
        // O servidor de mentira lembra que a primeira tarefa foi para a fila: uma foto refeita não a traz de volta.
        let na_fila = Arc::new(AtomicBool::new(false));
        let (da_foto, do_pedido) = (na_fila.clone(), na_fila.clone());
        let falso = servidor_com_pedidos(
            fluxo_parado,
            move |caminho| {
                let coluna = if da_foto.load(Ordering::SeqCst) { "pronta" } else { "backlog" };
                let tarefas = [
                    tarefa_de_mentira(TAREFA_UM, coluna),
                    tarefa_de_mentira(TAREFA_DOIS, "rodando"),
                    tarefa_de_mentira(TAREFA_TRES, "backlog"),
                ];
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
            },
            move |_, caminho| {
                if caminho == format!("/v1/tarefas/{TAREFA_UM}/mover") {
                    do_pedido.store(true, Ordering::SeqCst);
                    Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_UM, "pronta")))
                } else if caminho == format!("/v1/tarefas/{TAREFA_TRES}/mover") {
                    Some(recusa_de_mentira("movimento_invalido"))
                } else if caminho == format!("/v1/tarefas/{TAREFA_DOIS}/parar") {
                    Some(RespostaFalsa::json(204, ""))
                } else {
                    None
                }
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let pedidos_de = |tarefa_id: &str| chegaram(&falso, &format!("POST /v1/tarefas/{tarefa_id}/"));

        // Dois toques seguidos no mesmo botão, o segundo antes de a resposta do primeiro voltar: só um pedido sai.
        janela.update(&mut cx, |janela, cx| {
            janela.agir_na_tarefa(TAREFA_UM, Acao::PorNaFila, cx);
            assert!(aberta(janela).is_some_and(|sessao| sessao.quadro.em_curso(TAREFA_UM)));
            janela.agir_na_tarefa(TAREFA_UM, Acao::PorNaFila, cx);
        });
        esperar(&mut cx, &janela, "a primeira tarefa na fila", |janela| {
            coluna_no_app(janela, TAREFA_UM) == Some(ColunaDaTarefa::Pronta)
                && aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM))
        });
        assert_eq!(pedidos_de(TAREFA_UM), 1);

        // Com o pedido a caminho, o botão do cartão está na tela, apagado, e o clique nele não manda nada.
        marcar_pedido_a_caminho(&janela, &mut cx, TAREFA_TRES, true);
        assert!(na_tela(&mut cx, "acao-backlog-0") && !na_tela(&mut cx, "acao-backlog-1"));
        clicar(&mut cx, "acao-backlog-0");
        cx.run_until_parked();
        assert_eq!(pedidos_de(TAREFA_TRES), 0);
        // Nem a edição abre por cima de um pedido a caminho.
        janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_TRES, Acao::Editar, cx));
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
        // O pedido voltou: a edição abre, e o mesmo clique, no mesmo lugar, agora sai.
        marcar_pedido_a_caminho(&janela, &mut cx, TAREFA_TRES, false);
        janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_TRES, Acao::Editar, cx));
        janela.read_with(&cx, |janela, _| assert!(da_tarefa(janela).is_some()));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert!(sem_formulario(janela)));
        clicar(&mut cx, "acao-backlog-0");
        esperar(&mut cx, &janela, "a recusa do servidor", |janela| aviso_do_quadro(janela).is_some());
        assert_eq!(pedidos_de(TAREFA_TRES), 1);

        // "Parar": o servidor aceita, e até a tarefa sair de Rodando o botão diz "Parando…" e não manda outro.
        clicar(&mut cx, "acao-rodando-0");
        esperar(&mut cx, &janela, "o aceite de parar", |janela| aberta(janela).is_some_and(|sessao| sessao.quadro.parando(TAREFA_DOIS)));
        janela.read_with(&cx, |janela, _| {
            assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_DOIS)));
            // O pedido novo levou a frase do anterior.
            assert_eq!((coluna_no_app(janela, TAREFA_DOIS), aviso_do_quadro(janela)), (Some(ColunaDaTarefa::Rodando), None));
        });
        assert_eq!(pedidos_de(TAREFA_DOIS), 1);
        assert!(na_tela(&mut cx, "acao-rodando-0"));
        clicar(&mut cx, "acao-rodando-0");
        cx.run_until_parked();
        assert_eq!(pedidos_de(TAREFA_DOIS), 1);
        // Nem pelo caminho dos botões da tarefa aberta.
        janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(TAREFA_DOIS, Acao::Parar, cx));
        cx.run_until_parked();
        assert_eq!(pedidos_de(TAREFA_DOIS), 1);
    }

    #[gpui::test]
    fn parar_uma_tarefa_que_terminou_sozinha_nao_e_erro_na_tela(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| {
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "rodando")], true)
            },
            // A tentativa acabou antes de o pedido chegar, e o evento dela ainda não chegou ao app.
            |_, caminho| caminho.ends_with("/parar").then(|| recusa_de_mentira("sem_turno_ativo")),
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "acao-rodando-0");
        esperar(&mut cx, &janela, "a resposta do pedido de parar", |janela| {
            aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(TAREFA_UM))
        });
        assert_eq!(chegaram(&falso, &format!("POST /v1/tarefas/{TAREFA_UM}/parar ")), 1);
        janela.read_with(&cx, |janela, _| {
            assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None));
            assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.parando(TAREFA_UM)));
        });
        assert!(!na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "acao-rodando-0"));
    }

    #[gpui::test]
    fn retomar_na_faixa_da_fila_parada_manda_o_pedido_e_a_faixa_some_com_a_resposta(cx: &mut TestAppContext) {
        let tentativas = Arc::new(AtomicUsize::new(0));
        let do_servidor = tentativas.clone();
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], false),
            move |metodo, caminho| {
                (metodo == "POST" && caminho == "/v1/esteira/retomar").then(|| {
                    // A primeira tentativa cai no caminho; a segunda chega ao servidor.
                    if do_servidor.fetch_add(1, Ordering::SeqCst) == 0 {
                        RespostaFalsa::html(502)
                    } else {
                        RespostaFalsa::json(200, r#"{"andando":true}"#)
                    }
                })
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        assert!(na_tela(&mut cx, "esteira-parada") && na_tela(&mut cx, "retomar-esteira") && !na_tela(&mut cx, "aviso-do-quadro"));

        clicar(&mut cx, "retomar-esteira");
        esperar(&mut cx, &janela, "a frase da falha", |janela| aviso_do_quadro(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("a resposta de um proxy não desfaz o pareamento");
            assert_eq!(aviso_do_quadro(janela).as_deref(), Some("Algo no caminho até o servidor respondeu 502. Tente de novo."));
            assert_eq!((sessao.quadro.andando(), sessao.retomando), (Some(false), false));
        });
        assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "esteira-parada"));

        // Dois toques seguidos, o segundo antes de a resposta do primeiro voltar: só um pedido sai.
        janela.update(&mut cx, |janela, cx| {
            janela.retomar_esteira(cx);
            assert!(aberta(janela).is_some_and(|sessao| sessao.retomando));
            janela.retomar_esteira(cx);
        });
        esperar(&mut cx, &janela, "a fila andando", |janela| aberta(janela).is_some_and(|sessao| sessao.quadro.andando() == Some(true)));
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_quadro(janela), None);
            assert!(aberta(janela).is_some_and(|sessao| !sessao.retomando));
        });
        assert!(!na_tela(&mut cx, "esteira-parada") && !na_tela(&mut cx, "retomar-esteira") && !na_tela(&mut cx, "aviso-do-quadro"));
        assert_eq!(chegaram(&falso, "POST /v1/esteira/retomar "), 2);
    }

    #[gpui::test]
    fn o_template_apagado_em_outro_aparelho_sai_da_lista_e_da_escolha_do_formulario_aberto(cx: &mut TestAppContext) {
        // O fluxo abre, espera no portão e só então conta que o template foi apagado.
        let portao = Portao::default();
        let do_fluxo = portao.clone();
        let falso = servidor_com_quadro(
            move || {
                RespostaFalsa::fluxo(concat!(
                    "id: p-1\nevent: ping\ndata: \n\n",
                    "id: p-2\nevent: evento\ndata: {\"tipo\":\"template_apagado\",\"templateId\":\"templatetemplat1\"}\n\n"
                ))
                .esperando_no_meio(&do_fluxo)
                .segurando(Duration::from_secs(30))
            },
            |caminho| {
                if caminho == "/v1/templates" {
                    return RespostaFalsa::json(
                        200,
                        &format!(
                            r#"{{"templates":[{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":1}}]}}"#
                        ),
                    );
                }
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "nova-tarefa");
        assert!(na_tela(&mut cx, "tarefa-template-1") && !na_tela(&mut cx, "tarefa-template-2"));
        clicar(&mut cx, "tarefa-template-1");
        cx.simulate_input("Conferir");
        assert_eq!(escolhas(&janela, &mut cx).1.as_deref(), Some(TEMPLATE_DE_MENTIRA));

        portao.abrir();
        esperar(&mut cx, &janela, "a escolha de volta ao \"Sem template\"", |janela| {
            da_tarefa(janela).is_some_and(|formulario| formulario.template_id.is_none())
        });
        assert!(na_tela(&mut cx, "tarefa-template-0") && !na_tela(&mut cx, "tarefa-template-1"));
        // O formulário continua aberto, com o que a pessoa digitou.
        assert_eq!(textos_e_avisos(&janela, &mut cx), ("Conferir".into(), String::new(), ErrosTarefa::default()));
    }

    #[gpui::test]
    fn o_evento_do_proprio_apagar_que_chega_antes_da_resposta_nao_vira_aviso_de_outro_aparelho(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true),
            |metodo, caminho| {
                (metodo == "DELETE" && caminho == format!("/v1/ambientes/{AMBIENTE_UM}")).then(|| RespostaFalsa::json(204, ""))
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "renomear-ambiente");
        assert!(na_tela(&mut cx, "apagar-ambiente"));
        let credencial = janela.read_with(&cx, |janela, _| aberta(janela).expect("sessão").credencial.clone());

        // O clique em "Apagar ambiente" e, antes de a resposta dele voltar, o evento do servidor.
        janela.update(&mut cx, |janela, cx| {
            janela.apagar_ambiente(cx);
            let evento = Evento::AmbienteApagado { ambiente_id: AMBIENTE_UM.into() };
            janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(evento)), cx);
            assert_eq!((no_quadro(janela), aviso_da_sessao(janela)), (None, None));
            assert!(sem_formulario(janela));
        });
        esperar_fora(&mut cx, "o pedido de apagar no servidor", || chegaram(&falso, "DELETE /v1/ambientes/") == 1);
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!((no_quadro(janela), aviso_da_sessao(janela), ambientes_conhecidos(janela)), (None, None, 0));
            assert!(sem_formulario(janela));
        });
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "aviso-da-sessao") && !na_tela(&mut cx, "ambiente-0"));
    }

    // --- A tarefa aberta --------------------------------------------------------------------

    /// A tarefa cujo painel está na tela, aberta pelo cartão ou pela lista de arquivadas.
    fn tarefa_na_tela(janela: &Janela) -> Option<&TarefaAberta> {
        let Lugar::Quadro(aberto) = &aberta(janela)?.lugar else { return None };
        aberto.tarefa_na_tela()
    }

    fn id_da_tarefa_na_tela(janela: &Janela) -> Option<&str> {
        tarefa_na_tela(janela).map(|tarefa| tarefa.tarefa_id.as_str())
    }

    /// A tarefa está na tela, com a conversa e o histórico já buscados.
    fn tarefa_carregada(janela: &Janela, tarefa_id: &str) -> bool {
        tarefa_na_tela(janela).is_some_and(|tarefa| {
            tarefa.tarefa_id == tarefa_id && tarefa.carga_da_conversa == Carga::Pronta && tarefa.carga_do_historico == Carga::Pronta
        })
    }

    /// As linhas do histórico da tarefa que está na tela.
    fn historico(janela: &Janela) -> Vec<String> {
        tarefa_na_tela(janela).map(|tarefa| tarefa.passagens.iter().map(linha_da_passagem).collect()).unwrap_or_default()
    }

    fn ultima_do_historico(janela: &Janela) -> Option<String> {
        historico(janela).pop()
    }

    fn seqs_da_tarefa(janela: &Janela) -> Vec<u64> {
        tarefa_na_tela(janela).map(|tarefa| tarefa.conversa.mensagens.iter().map(|mensagem| mensagem.seq).collect()).unwrap_or_default()
    }

    fn ultimo_texto_da_tarefa(janela: &Janela) -> Option<String> {
        tarefa_na_tela(janela)?.conversa.mensagens.last().map(|mensagem| mensagem.texto.clone())
    }

    /// A abertura da tarefa que está na tela.
    fn abertura_na_tela(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> u64 {
        janela.read_with(cx, |janela, _| tarefa_na_tela(janela).expect("tarefa aberta").abertura)
    }

    fn credencial_da(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> Credencial {
        janela.read_with(cx, |janela, _| aberta(janela).expect("sessão").credencial.clone())
    }

    /// Os botões de ação da tarefa aberta, na ordem da tabela das colunas.
    const BOTOES_DA_TAREFA: [&str; 7] = [
        "tarefa-por-na-fila",
        "tarefa-tirar-da-fila",
        "tarefa-parar",
        "tarefa-mandar-de-novo",
        "tarefa-para-o-backlog",
        "tarefa-editar",
        "tarefa-arquivar",
    ];

    /// Os botões de ação que estão na tela.
    fn botoes_da_tarefa(cx: &mut VisualTestContext) -> Vec<&'static str> {
        BOTOES_DA_TAREFA.into_iter().filter(|seletor| na_tela(cx, seletor)).collect()
    }

    /// Os pedidos cujos cartões têm botões de decisão, pelo id.
    fn pedidos_com_botoes(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> Vec<String> {
        cx.run_until_parked();
        janela.read_with(cx, |janela, _| {
            let mut ids: Vec<String> = aberta(janela).map(|sessao| sessao.foco_dos_cartoes.keys().cloned().collect()).unwrap_or_default();
            ids.sort();
            ids
        })
    }

    /// O teclado está na janela, sem campo e sem botão.
    fn teclado_na_janela(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        cx.update(|window, cx| janela.read(cx).foco.is_focused(window))
    }

    /// As arquivadas da lista que está aberta, pelo título, na ordem da tela.
    fn titulos_das_arquivadas(janela: &Janela) -> Option<Vec<String>> {
        let Lugar::Quadro(aberto) = &aberta(janela)?.lugar else { return None };
        let arquivadas = aberto.arquivadas.as_ref().filter(|arquivadas| arquivadas.carga == Carga::Pronta)?;
        Some(arquivadas.tarefas.iter().map(|tarefa| tarefa.titulo.clone()).collect())
    }

    #[gpui::test]
    fn o_clique_no_cartao_abre_a_tarefa_e_cada_botao_dela_muda_a_tarefa_no_servidor(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let no_servidor = |tarefa: &Tarefa| tarefa_no_servidor(&credencial, tarefa);
        let livre = |janela: &Janela, tarefa: &Tarefa| {
            aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&tarefa.id) && !sessao.quadro.parando(&tarefa.id))
        };
        let primeira = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "!comando ls -la");

        // O clique no cartão troca as colunas pelo painel da tarefa: os botões do Backlog, o
        // histórico e a conversa, sem campo de mensagem.
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| tarefa_carregada(janela, &primeira.id));
        assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "conversa-da-tarefa") && na_tela(&mut cx, "historico-da-tarefa"));
        assert!(!na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "tarefa-buscar-de-novo"));
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
            assert_eq!(historico(janela), ["Backlog · criada"]);
            assert!(seqs_da_tarefa(janela).is_empty(), "a tarefa ainda não rodou");
        });

        // "Pôr na fila": com o bot livre, a tarefa começa na hora e para no pedido de aprovação.
        clicar(&mut cx, "tarefa-por-na-fila");
        esperar_fora(&mut cx, "a primeira rodando, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Rodando);
        esperar(&mut cx, &janela, "o pedido da tarefa e o histórico até Rodando", |janela| {
            livre(janela, &primeira)
                && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&primeira.id))
                && historico(janela) == ["Backlog · criada", "Pronta · movida pela pessoa", "Rodando · chamada pela fila"]
        });
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-parar"]);
        assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "selo-da-tarefa"));

        // "Parar": a tentativa acaba em Falhou. A resposta do parar não traz a tarefa: o histórico vem pelo evento.
        clicar(&mut cx, "tarefa-parar");
        esperar_fora(&mut cx, "a primeira parada, no servidor", || no_servidor(&primeira).coluna == ColunaDaTarefa::Falhou);
        esperar(&mut cx, &janela, "a primeira em Falhou, com o histórico", |janela| {
            livre(janela, &primeira)
                && coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Falhou)
                && ultima_do_historico(janela).as_deref() == Some("Falhou · parada pela pessoa")
        });
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-mandar-de-novo", "tarefa-para-o-backlog", "tarefa-editar", "tarefa-arquivar"]);
        assert!(!na_tela(&mut cx, "aprovar"), "parada a tentativa, o pedido dela não espera mais ninguém");

        // "Mandar de novo": outra tentativa. O servidor põe um aviso de nova tentativa antes do
        // texto, e o motor simulado, que só pede aprovação com o "!comando" no começo, termina a tarefa.
        clicar(&mut cx, "tarefa-mandar-de-novo");
        esperar_fora(&mut cx, "a segunda tentativa terminada, no servidor", || {
            let tarefa = no_servidor(&primeira);
            (tarefa.coluna, tarefa.tentativas) == (ColunaDaTarefa::Concluida, 2)
        });
        esperar(&mut cx, &janela, "a primeira concluída, com o histórico", |janela| {
            livre(janela, &primeira)
                && coluna_no_app(janela, &primeira.id) == Some(ColunaDaTarefa::Concluida)
                && ultima_do_historico(janela).as_deref() == Some("Concluída · o bot terminou")
        });
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-arquivar"]);

        // "Voltar": as colunas de novo, com a tarefa na dela e sem cartão de pedido.
        clicar(&mut cx, "voltar-ao-quadro");
        assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "tarefa-concluida-0") && !na_tela(&mut cx, "tarefa-rodando-0"));
        assert!(!na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));
        janela
            .read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela)), (Some(ambiente.id.as_str()), None)));

        // Outra tarefa ocupa o bot, parada no pedido de aprovação dela: a segunda, posta na fila, espera em Pronta.
        let ocupada = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando whoami", None);
        esperar(&mut cx, &janela, "a tarefa que ocupa o bot", |janela| {
            coluna_no_app(janela, &ocupada.id) == Some(ColunaDaTarefa::Rodando)
                && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&ocupada.id))
        });
        let segunda = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Segunda");
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a segunda tarefa aberta", |janela| tarefa_carregada(janela, &segunda.id));
        clicar(&mut cx, "tarefa-por-na-fila");
        esperar_fora(&mut cx, "a segunda na fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Pronta);
        esperar(&mut cx, &janela, "a segunda em Pronta, com o histórico", |janela| {
            livre(janela, &segunda)
                && coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Pronta)
                && historico(janela) == ["Backlog · criada", "Pronta · movida pela pessoa"]
        });
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-tirar-da-fila", "tarefa-editar"]);

        // "Tirar da fila": de volta ao Backlog.
        clicar(&mut cx, "tarefa-tirar-da-fila");
        esperar_fora(&mut cx, "a segunda fora da fila, no servidor", || no_servidor(&segunda).coluna == ColunaDaTarefa::Backlog);
        esperar(&mut cx, &janela, "a segunda no Backlog, com o histórico", |janela| {
            livre(janela, &segunda)
                && coluna_no_app(janela, &segunda.id) == Some(ColunaDaTarefa::Backlog)
                && historico(janela) == ["Backlog · criada", "Pronta · movida pela pessoa", "Backlog · movida pela pessoa"]
        });

        // "Editar": o formulário abre por cima da tarefa, e salvar volta a ela.
        clicar(&mut cx, "tarefa-editar");
        assert!(na_tela(&mut cx, "salvar-tarefa") && !na_tela(&mut cx, "tarefa-aberta"));
        cx.simulate_input(" de novo");
        clicar(&mut cx, "salvar-tarefa");
        esperar_fora(&mut cx, "o título novo, no servidor", || no_servidor(&segunda).titulo == "Segunda de novo");
        esperar(&mut cx, &janela, "a tarefa aberta de novo", |janela| {
            sem_formulario(janela) && livre(janela, &segunda) && id_da_tarefa_na_tela(janela) == Some(segunda.id.as_str())
        });
        assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "titulo-da-tarefa"));

        // "Arquivar": a tarefa sai do quadro, o painel dela fecha, e não há aviso: foi a própria pessoa.
        clicar(&mut cx, "tarefa-arquivar");
        esperar_fora(&mut cx, "a segunda arquivada, no servidor", || no_servidor(&segunda).arquivada_em.is_some());
        esperar(&mut cx, &janela, "a segunda fora do quadro", |janela| {
            coluna_no_app(janela, &segunda.id).is_none() && id_da_tarefa_na_tela(janela).is_none()
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "aviso-do-quadro"));
        janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));

        // A que roda: parada e, de Falhou, "Voltar ao Backlog".
        clicar(&mut cx, "tarefa-rodando-0");
        esperar(&mut cx, &janela, "a tarefa que roda, aberta", |janela| tarefa_carregada(janela, &ocupada.id));
        clicar(&mut cx, "tarefa-parar");
        esperar_fora(&mut cx, "a que rodava parada, no servidor", || no_servidor(&ocupada).coluna == ColunaDaTarefa::Falhou);
        esperar(&mut cx, &janela, "a que rodava em Falhou", |janela| {
            livre(janela, &ocupada) && coluna_no_app(janela, &ocupada.id) == Some(ColunaDaTarefa::Falhou)
        });
        clicar(&mut cx, "tarefa-para-o-backlog");
        esperar_fora(&mut cx, "a que rodava no Backlog, no servidor", || no_servidor(&ocupada).coluna == ColunaDaTarefa::Backlog);
        esperar(&mut cx, &janela, "a que rodava no Backlog, com o histórico", |janela| {
            livre(janela, &ocupada)
                && coluna_no_app(janela, &ocupada.id) == Some(ColunaDaTarefa::Backlog)
                && ultima_do_historico(janela).as_deref() == Some("Backlog · movida pela pessoa")
        });
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
        janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));
    }

    #[gpui::test]
    fn na_tarefa_aberta_o_cartao_do_pedido_aprova_e_nega_pelo_clique_e_pelo_teclado(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        // Outro aparelho põe uma tarefa na fila; ela roda até o pedido de aprovação, e a pessoa a abre pelo cartão.
        let abrir_a_que_espera = |cx: &mut VisualTestContext, titulo: &str| {
            let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, titulo, None);
            esperar(cx, &janela, "a tarefa rodando, à espera da pessoa", |janela| {
                coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
                    && selo_no_app(janela, &tarefa.id) == Some(Selo::EsperaAprovacao)
            });
            // Nas colunas o pedido é só o selo do cartão da tarefa: não há o que decidir ali.
            assert!(na_tela(cx, "tarefa-rodando-0") && !na_tela(cx, "aprovar") && !na_tela(cx, "pedido-pendente"));
            assert_eq!(pedidos_com_botoes(&janela, cx), Vec::<String>::new());
            clicar(cx, "tarefa-rodando-0");
            esperar(cx, &janela, "a tarefa aberta, com a conversa", |janela| {
                tarefa_carregada(janela, &tarefa.id) && seqs_da_tarefa(janela).len() == 2
            });
            let pedido = janela.read_with(cx, |janela, _| {
                let sessao = aberta(janela).expect("sessão");
                let pendentes: Vec<Aprovacao> = sessao
                    .aprovacoes
                    .da_tarefa(&tarefa.id)
                    .into_iter()
                    .filter(|aprovacao| aprovacao.estado == AprovacaoEstado::Pendente)
                    .cloned()
                    .collect();
                assert_eq!(pendentes.len(), 1, "um pedido pendente da tarefa: {pendentes:?}");
                pendentes[0].clone()
            });
            assert_eq!(pedidos_com_botoes(&janela, cx), std::slice::from_ref(&pedido.id));
            (tarefa, pedido)
        };
        let estado = |janela: &Janela, pedido: &Aprovacao| aberta(janela)?.aprovacoes.obter(&pedido.id).map(|aprovacao| aprovacao.estado);
        let terminou = |cx: &mut VisualTestContext, tarefa: &Tarefa, pedido: &Aprovacao, como: AprovacaoEstado| {
            esperar_fora(cx, "a tarefa terminada, no servidor", || coluna_no_servidor(&credencial, tarefa) == ColunaDaTarefa::Concluida);
            esperar(cx, &janela, "o pedido resolvido e a tarefa concluída", |janela| {
                estado(janela, pedido) == Some(como)
                    && coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Concluida)
                    && ultima_do_historico(janela).as_deref() == Some("Concluída · o bot terminou")
                    && aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty())
            });
            // Resolvido, o cartão vira uma linha da conversa da tarefa.
            assert!(!na_tela(cx, "aprovar") && !na_tela(cx, "pedido-pendente") && na_tela(cx, "pedido-resolvido"));
            assert_eq!(pedidos_com_botoes(&janela, cx), Vec::<String>::new());
        };

        // Pelo clique, "Aprovar": o cartão está no meio da conversa da tarefa, com o pedido inteiro.
        let (primeira, pedido) = abrir_a_que_espera(&mut cx, "!comando ls -la");
        assert_eq!(pedido.tarefa_id.as_deref(), Some(primeira.id.as_str()));
        assert!(pedido.resumo.contains("ls -la"), "o cartão mostra o comando: {:?}", pedido.resumo);
        let (lista, cartao, botao) = (area(&mut cx, "conversa-da-tarefa"), area(&mut cx, "pedido-pendente"), area(&mut cx, "aprovar"));
        assert!(lista.intersects(&cartao) && cartao.left() >= lista.left() && cartao.right() <= lista.right(), "{cartao:?} em {lista:?}");
        assert!(cartao.intersects(&botao) && na_tela(&mut cx, "negar"), "{botao:?} em {cartao:?}");
        clicar(&mut cx, "aprovar");
        terminou(&mut cx, &primeira, &pedido, AprovacaoEstado::Aprovada);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(ultimo_texto_da_tarefa(janela).as_deref(), Some("Comando permitido: ls -la"));
            assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None));
        });
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-arquivar"]);
        // Decidido pelo clique, o teclado não fica em botão nenhum: a tarefa aberta não tem campo.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert!(teclado_na_janela(&janela, &mut cx));
        clicar(&mut cx, "voltar-ao-quadro");

        // Pelo clique, "Negar": a ação não roda.
        let (segunda, pedido) = abrir_a_que_espera(&mut cx, "!gravar notas.txt");
        clicar(&mut cx, "negar");
        terminou(&mut cx, &segunda, &pedido, AprovacaoEstado::Negada);
        janela.read_with(&cx, |janela, _| {
            assert!(ultimo_texto_da_tarefa(janela).is_some_and(|texto| texto.starts_with("Gravação negada")), "a ação não rodou");
        });
        clicar(&mut cx, "voltar-ao-quadro");

        // Pelo teclado: ele começa na janela, onde Enter e Espaço não decidem nada.
        let (terceira, pedido) = abrir_a_que_espera(&mut cx, "!comando whoami");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        cx.simulate_keystrokes("enter space enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estado(janela, &pedido), Some(AprovacaoEstado::Pendente));
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        // Tab para no "Aprovar" do cartão, e Espaço aprova.
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar)));
        cx.simulate_keystrokes("space");
        terminou(&mut cx, &terceira, &pedido, AprovacaoEstado::Aprovada);
        janela.read_with(&cx, |janela, _| assert_eq!(ultimo_texto_da_tarefa(janela).as_deref(), Some("Comando permitido: whoami")));
        // Decidido o pedido, o botão some e o teclado fica na janela.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert!(teclado_na_janela(&janela, &mut cx));
        clicar(&mut cx, "voltar-ao-quadro");

        // Tab e Shift+Tab andam só pelos dois botões do cartão, e Enter no "Negar" nega.
        let (quarta, pedido) = abrir_a_que_espera(&mut cx, "!gravar outras.txt");
        let no_aprovar = Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Aprovar));
        let no_negar = Some((pedido.id.clone(), DecisaoAprovacaoDecisao::Negar));
        cx.simulate_keystrokes("tab tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_negar);
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_aprovar, "sem campo na tela, o Tab dá a volta nos botões");
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_negar);
        janela.read_with(&cx, |janela, _| assert_eq!(estado(janela, &pedido), Some(AprovacaoEstado::Pendente), "andar não decide nada"));
        cx.simulate_keystrokes("enter");
        terminou(&mut cx, &quarta, &pedido, AprovacaoEstado::Negada);
        assert!(Api::new().listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.is_empty());
    }

    #[gpui::test]
    fn o_clique_no_aviso_do_sistema_de_um_pedido_de_tarefa_abre_a_tarefa_com_o_cartao_dele(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let (api, credencial) = (Api::new(), guardada.credencial());
        let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
        esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);

        // A pessoa está na conversa do bot, com a janela fora da frente, quando a tarefa pede aprovação.
        cx.deactivate_window();
        let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando uptime", None);
        esperar(&mut cx, &janela, "o pedido da tarefa conhecido", |janela| {
            coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
                && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&tarefa.id))
        });
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
        assert!(!avisos[0].body.contains("uptime") && !avisos[0].title.contains("uptime"), "o aviso não leva o pedido: {avisos:?}");

        // O clique no aviso leva ao quadro do ambiente da tarefa, com ela aberta e o cartão à vista.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "a tarefa aberta no quadro dela", |janela| {
            no_quadro(janela) == Some(ambiente.id.as_str()) && tarefa_carregada(janela, &tarefa.id) && seqs_da_tarefa(janela).len() == 2
        });
        assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "coluna-backlog"));
        let (lista, botao) = (area(&mut cx, "conversa-da-tarefa"), area(&mut cx, "aprovar"));
        assert!(lista.intersects(&botao) && botao.bottom() <= lista.bottom(), "o cartão está à vista: {botao:?} em {lista:?}");

        // O aviso só traz a pessoa ao cartão. O teclado saiu do campo de mensagem, que deixou a
        // tela, e ficou na janela: Enter e Espaço logo depois do aviso não decidem nada.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert!(teclado_na_janela(&janela, &mut cx));
        cx.simulate_keystrokes("enter space enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        assert_eq!(api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.len(), 1, "o pedido continua pendente no servidor");

        // Quem decide é o botão do cartão.
        clicar(&mut cx, "aprovar");
        esperar_fora(&mut cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
    }

    #[gpui::test]
    fn a_lista_de_arquivadas_e_buscada_a_cada_abertura_e_a_arquivada_abre_so_para_leitura(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let (api, credencial) = (Api::new(), guardada.credencial());
        // Uma tarefa que rodou até o fim e que outro aparelho arquivou.
        let arquivar_a_que_rodou = |cx: &mut VisualTestContext, titulo: &str| {
            let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, titulo, None);
            esperar_fora(cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
            api.arquivar_tarefa(&credencial, &tarefa.id).expect("arquivar de outro aparelho");
            tarefa
        };
        let primeira = arquivar_a_que_rodou(&mut cx, "Primeira");
        assert!(na_tela(&mut cx, "ver-arquivadas") && !na_tela(&mut cx, "arquivadas"));

        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "a lista de arquivadas", |janela| titulos_das_arquivadas(janela).is_some());
        janela.read_with(&cx, |janela, _| assert_eq!(titulos_das_arquivadas(janela), Some(vec!["Primeira".to_owned()])));
        assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "arquivada-1"));
        assert!(!na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "arquivadas-sem-lista"));

        // A arquivada abre por cima da lista: a conversa e o histórico dela, e botão de ação nenhum.
        clicar(&mut cx, "arquivada-0");
        esperar(&mut cx, &janela, "a arquivada aberta", |janela| {
            tarefa_carregada(janela, &primeira.id) && seqs_da_tarefa(janela).len() == 2
        });
        assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "arquivadas"));
        assert_eq!(botoes_da_tarefa(&mut cx), Vec::<&str>::new());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                historico(janela),
                ["Backlog · criada", "Pronta · movida pela pessoa", "Rodando · chamada pela fila", "Concluída · o bot terminou"]
            );
        });
        // Nem pelo caminho que os botões chamam ela muda: o quadro não a tem.
        janela.update(&mut cx, |janela, cx| janela.agir_na_tarefa(&primeira.id, Acao::Arquivar, cx));
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| assert!(aberta(janela).is_some_and(|sessao| !sessao.quadro.em_curso(&primeira.id))));

        // "Voltar" fecha a arquivada e mostra a lista; "Fechar" volta às colunas.
        clicar(&mut cx, "voltar-ao-quadro");
        assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "tarefa-aberta"));
        clicar(&mut cx, "fechar-arquivadas");
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "arquivadas"));

        // Outra tarefa é arquivada com a lista fechada: aberta de novo, a lista vem do servidor,
        // com a arquivada por último no alto.
        let segunda = arquivar_a_que_rodou(&mut cx, "Segunda");
        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "a lista de arquivadas, de novo", |janela| titulos_das_arquivadas(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(titulos_das_arquivadas(janela), Some(vec!["Segunda".to_owned(), "Primeira".to_owned()]));
        });
        clicar(&mut cx, "arquivada-0");
        esperar(&mut cx, &janela, "a segunda arquivada aberta", |janela| tarefa_carregada(janela, &segunda.id));
        clicar(&mut cx, "voltar-ao-quadro");
        clicar(&mut cx, "fechar-arquivadas");

        // A tarefa aberta que outro aparelho arquiva: o painel fecha, e a pessoa fica sabendo por quê.
        let ativa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Ativa");
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a tarefa ativa aberta", |janela| tarefa_carregada(janela, &ativa.id));
        api.arquivar_tarefa(&credencial, &ativa.id).expect("arquivar de outro aparelho");
        esperar(&mut cx, &janela, "o painel fechado, com o aviso", |janela| {
            id_da_tarefa_na_tela(janela).is_none() && aviso_do_quadro(janela).is_some()
        });
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_quadro(janela).as_deref(), Some(AVISO_DE_TAREFA_ARQUIVADA));
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "aviso-do-quadro") && !na_tela(&mut cx, "tarefa-aberta"));
        assert_eq!(tarefas_no_servidor(&credencial, &ambiente).iter().filter(|tarefa| tarefa.arquivada_em.is_some()).count(), 3);
    }

    #[gpui::test]
    fn esc_fecha_uma_camada_por_vez_da_arquivada_aberta_ate_as_colunas(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let (api, credencial) = (Api::new(), guardada.credencial());
        let arquivada = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Arquivada");
        api.arquivar_tarefa(&credencial, &arquivada.id).expect("arquivar de outro aparelho");
        esperar(&mut cx, &janela, "a arquivada fora do quadro", |janela| coluna_no_app(janela, &arquivada.id).is_none());
        let ativa = criar_tarefa_pela_api(&mut cx, &janela, &credencial, (&ambiente, &bot), "Ativa");
        // De cima para baixo: a tela "Motores", o formulário do quadro, a arquivada aberta, a lista
        // de arquivadas e a tarefa aberta pelo cartão.
        let camadas = |janela: &Janela| {
            let sessao = aberta(janela).expect("sessão");
            let Lugar::Quadro(aberto) = &sessao.lugar else { panic!("fora do quadro") };
            (
                sessao.motores.is_some(),
                sessao.formulario_do_quadro.is_some(),
                aberto.arquivadas.as_ref().and_then(|arquivadas| arquivadas.aberta.as_ref()).map(|tarefa| tarefa.tarefa_id.clone()),
                aberto.arquivadas.is_some(),
                aberto.tarefa.as_ref().map(|tarefa| tarefa.tarefa_id.clone()),
            )
        };
        let (da_arquivada, da_ativa) = (Some(arquivada.id.clone()), Some(ativa.id.clone()));

        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a tarefa ativa aberta", |janela| tarefa_carregada(janela, &ativa.id));
        // O cabeçalho do quadro continua na tela: a lista de arquivadas abre por cima da tarefa.
        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "a lista de arquivadas", |janela| titulos_das_arquivadas(janela).is_some());
        assert!(na_tela(&mut cx, "arquivadas") && !na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "tarefa-por-na-fila"));
        clicar(&mut cx, "arquivada-0");
        esperar(&mut cx, &janela, "a arquivada aberta", |janela| tarefa_carregada(janela, &arquivada.id));
        clicar(&mut cx, "motores");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (true, false, da_arquivada.clone(), true, da_ativa.clone())));
        assert!(!na_tela(&mut cx, "tarefa-aberta"));

        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, da_arquivada.clone(), true, da_ativa.clone())));
        assert!(na_tela(&mut cx, "tarefa-aberta") && botoes_da_tarefa(&mut cx).is_empty());

        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, true, da_ativa.clone())));
        assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivada-0") && !na_tela(&mut cx, "tarefa-aberta"));

        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, false, da_ativa.clone())));
        assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "arquivadas"));
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);

        // O formulário de edição abre por cima da tarefa: Esc fecha só ele, sem salvar.
        clicar(&mut cx, "tarefa-editar");
        cx.simulate_input(" que não fica");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, true, None, false, da_ativa.clone())));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, false, da_ativa.clone())));
        assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "salvar-tarefa"));

        // A tarefa aberta fecha, e as colunas voltam; daí em diante Esc não faz nada.
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert_eq!(camadas(janela), (false, false, None, false, None)));
        assert!(na_tela(&mut cx, "coluna-backlog") && na_tela(&mut cx, "tarefa-backlog-0") && !na_tela(&mut cx, "tarefa-aberta"));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| {
            assert_eq!(camadas(janela), (false, false, None, false, None));
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        });
        assert!(na_tela(&mut cx, "coluna-backlog"));
        // Nada mudou no servidor pelo caminho.
        assert_eq!(tarefa_no_servidor(&credencial, &ativa), ativa);
    }

    // --- A tarefa aberta, contra o servidor de mentira ---------------------------------------

    const PEDIDO_UM: &str = "aprovacao0000001";
    const PEDIDO_DOIS: &str = "aprovacao0000002";
    const PEDIDO_TRES: &str = "aprovacao0000003";
    const PEDIDO_QUATRO: &str = "aprovacao0000004";

    /// Um pedido de aprovação do bot de mentira: de uma tarefa, ou feito na conversa dele.
    fn pedido_de_tarefa(id: &str, tarefa_id: Option<&str>, estado: AprovacaoEstado, criada_em: u64) -> Aprovacao {
        Aprovacao {
            id: id.into(),
            bot_id: BOT_DE_MENTIRA.into(),
            mensagem_id: "mensagem00000001".into(),
            ferramenta: "Bash".into(),
            resumo: "ls".into(),
            estado,
            criada_em,
            resolvida_em: (estado != AprovacaoEstado::Pendente).then_some(criada_em + 10),
            tarefa_id: tarefa_id.map(str::to_owned),
        }
    }

    /// O mesmo pedido, como o servidor o manda.
    fn pedido_de_tarefa_de_mentira(id: &str, tarefa_id: Option<&str>, estado: &str, criada_em: u64) -> String {
        let resolvida_em = if estado == "pendente" { "null".to_owned() } else { (criada_em + 10).to_string() };
        let da_tarefa = tarefa_id.map(|tarefa_id| format!(r#","tarefaId":"{tarefa_id}""#)).unwrap_or_default();
        format!(
            r#"{{"id":"{id}","botId":"{BOT_DE_MENTIRA}","mensagemId":"mensagem00000001","ferramenta":"Bash","resumo":"ls","estado":"{estado}","criadaEm":{criada_em},"resolvidaEm":{resolvida_em}{da_tarefa}}}"#
        )
    }

    /// Uma mensagem da conversa da primeira tarefa: as ímpares são o pedido, as pares, a resposta.
    fn mensagem_da_tarefa(seq: u64) -> Mensagem {
        Mensagem {
            id: format!("mensagem{seq:08}"),
            bot_id: BOT_DE_MENTIRA.into(),
            seq,
            papel: if seq % 2 == 1 { MensagemPapel::Usuario } else { MensagemPapel::Bot },
            texto: format!("mensagem {seq}"),
            estado: MensagemEstado::Completa,
            criada_em: seq,
            tarefa_id: Some(TAREFA_UM.into()),
        }
    }

    /// Uma página da conversa da primeira tarefa, como o servidor a manda.
    fn pagina_de_mentira(seqs: std::ops::RangeInclusive<u64>, tem_mais: bool) -> RespostaFalsa {
        let mensagens: Vec<String> = seqs
            .map(|seq| {
                let papel = if seq % 2 == 1 { "usuario" } else { "bot" };
                format!(
                    r#"{{"id":"mensagem{seq:08}","botId":"{BOT_DE_MENTIRA}","seq":{seq},"papel":"{papel}","texto":"mensagem {seq}","estado":"completa","criadaEm":{seq},"tarefaId":"{TAREFA_UM}"}}"#
                )
            })
            .collect();
        RespostaFalsa::json(200, &format!(r#"{{"mensagens":[{}],"temMais":{tem_mais}}}"#, mensagens.join(",")))
    }

    /// As primeiras `quantas` passagens de uma tarefa que foi criada, posta na fila e chamada por ela.
    fn passagens_de_mentira(tarefa_id: &str, quantas: usize) -> RespostaFalsa {
        const PASSOS: [(&str, &str, &str); 3] =
            [("null", "backlog", "criada"), (r#""backlog""#, "pronta", "pessoa"), (r#""pronta""#, "rodando", "fila")];
        let passagens: Vec<String> = PASSOS
            .iter()
            .take(quantas)
            .zip(1..)
            .map(|((de, para, causa), seq)| {
                format!(
                    r#"{{"id":"passagem0000000{seq}","tarefaId":"{tarefa_id}","seq":{seq},"de":{de},"para":"{para}","causa":"{causa}","mensagemId":null,"criadaEm":{seq}}}"#
                )
            })
            .collect();
        RespostaFalsa::json(200, &format!(r#"{{"passagens":[{}]}}"#, passagens.join(",")))
    }

    /// O bot de mentira, ocupado com a primeira tarefa.
    fn bot_rodando_a_tarefa() -> RespostaFalsa {
        RespostaFalsa::json(
            200,
            &format!(
                r#"{{"bots":[{{"id":"{BOT_DE_MENTIRA}","nome":"Scout","instrucoes":"","modelo":null,"motor":"claude-code","esforco":null,"criadoEm":1,"atualizadoEm":1,"turnoAtivo":true,"tarefaAtiva":"{TAREFA_UM}"}}]}}"#
            ),
        )
    }

    /// Entrega um evento à janela, como o fluxo de eventos faria.
    fn chegar_do_fluxo(janela: &Entity<Janela>, cx: &mut VisualTestContext, evento: Evento) {
        let credencial = credencial_da(janela, cx);
        janela.update(cx, |janela, cx| janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(evento)), cx));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn so_os_pedidos_da_tarefa_aberta_tem_botoes_nela_e_o_teclado_nao_passa_ao_botao_de_outro_cartao(cx: &mut TestAppContext) {
        // O servidor de verdade só tem um pedido pendente por tarefa de cada vez; este tem dois da
        // primeira tarefa, um de outra e um feito na conversa do bot. Ele não lê o corpo da
        // decisão: responde pelo pedido a que ela foi endereçada.
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                let tarefas = [tarefa_de_mentira(TAREFA_UM, "rodando"), tarefa_de_mentira(TAREFA_DOIS, "rodando")];
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
            },
            |metodo, caminho| {
                if metodo == "POST" && caminho == format!("/v1/aprovacoes/{PEDIDO_UM}") {
                    Some(RespostaFalsa::json(200, &pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "aprovada", 2)))
                } else if metodo == "POST" && caminho == format!("/v1/aprovacoes/{PEDIDO_DOIS}") {
                    Some(RespostaFalsa::json(200, &pedido_de_tarefa_de_mentira(PEDIDO_DOIS, Some(TAREFA_UM), "negada", 3)))
                } else if caminho == "/v1/aprovacoes" {
                    let pendentes = [
                        pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "pendente", 2),
                        pedido_de_tarefa_de_mentira(PEDIDO_DOIS, Some(TAREFA_UM), "pendente", 3),
                        pedido_de_tarefa_de_mentira(PEDIDO_TRES, Some(TAREFA_DOIS), "pendente", 4),
                        pedido_de_tarefa_de_mentira(PEDIDO_QUATRO, None, "pendente", 5),
                    ];
                    Some(RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{}]}}"#, pendentes.join(","))))
                } else if caminho == "/v1/bots" {
                    Some(bot_rodando_a_tarefa())
                } else {
                    caminho.ends_with("/tarefas?arquivadas=1").then(|| RespostaFalsa::json(200, r#"{"tarefas":[]}"#))
                }
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        esperar(&mut cx, &janela, "os quatro pedidos pendentes", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente; 4]);
        let decisoes = || {
            let linhas = falso.pedidos().into_iter().map(|pedido| pedido.linha);
            linhas.filter(|linha| linha.starts_with("POST /v1/aprovacoes/")).collect::<Vec<_>>()
        };
        let decisao_do = |id: &str| format!("POST /v1/aprovacoes/{id} HTTP/1.1");
        let estado = |janela: &Janela, id: &str| aberta(janela)?.aprovacoes.obter(id).map(|aprovacao| aprovacao.estado);
        let no_botao = |id: &str, decisao| Some((id.to_owned(), decisao));

        // Nas colunas, nenhum cartão de pedido: o Tab não tem aonde ir.
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);

        // Na primeira tarefa aberta, só os dois pedidos dela têm botões.
        clicar(&mut cx, "tarefa-rodando-0");
        esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| {
            tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
        });
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
        for esperado in [
            no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Aprovar),
            no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Negar),
            no_botao(PEDIDO_DOIS, DecisaoAprovacaoDecisao::Aprovar),
            no_botao(PEDIDO_DOIS, DecisaoAprovacaoDecisao::Negar),
            no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Aprovar),
        ] {
            cx.simulate_keystrokes("tab");
            assert_eq!(botao_com_o_teclado(&janela, &mut cx), esperado);
        }
        assert_eq!(decisoes(), Vec::<String>::new(), "andar entre os botões não decide nada");

        // Com a lista de arquivadas por cima, os cartões da tarefa que ficou por baixo saem da
        // tela e ficam sem botões: nem Tab nem Enter nem Espaço decidem o que a pessoa não vê.
        clicar(&mut cx, "ver-arquivadas");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        assert!(na_tela(&mut cx, "arquivadas") && !na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));
        cx.simulate_keystrokes("tab enter tab space");
        cx.run_until_parked();
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert_eq!(decisoes(), Vec::<String>::new(), "sem cartão na tela, nada se decide");
        clicar(&mut cx, "fechar-arquivadas");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_botao(PEDIDO_UM, DecisaoAprovacaoDecisao::Aprovar));

        // Enter no "Aprovar" do primeiro cartão decide o primeiro pedido, e só ele.
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "o primeiro pedido aprovado", |janela| {
            estado(janela, PEDIDO_UM) == Some(AprovacaoEstado::Aprovada) && aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty())
        });
        assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM)], "uma decisão, e a do pedido do botão");

        // O cartão que ficou é agora o primeiro com botões, mas o teclado não foi para o botão
        // dele: ficou na janela. Enter e Espaço, agora, não decidem o outro pedido.
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_DOIS]);
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert!(teclado_na_janela(&janela, &mut cx));
        cx.simulate_keystrokes("enter space enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estado(janela, PEDIDO_DOIS), Some(AprovacaoEstado::Pendente));
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM)], "o pedido do outro cartão continua à espera da pessoa");

        // Para decidir o outro, a pessoa vai até o botão dele: Tab, Tab, e Espaço no "Negar".
        cx.simulate_keystrokes("tab tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), no_botao(PEDIDO_DOIS, DecisaoAprovacaoDecisao::Negar));
        cx.simulate_keystrokes("space");
        esperar(&mut cx, &janela, "o segundo pedido negado", |janela| estado(janela, PEDIDO_DOIS) == Some(AprovacaoEstado::Negada));
        assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM), decisao_do(PEDIDO_DOIS)]);
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente"));

        // Na conversa do bot, só o pedido feito nela tem cartão; o das tarefas é a linha que leva à tarefa.
        clicar(&mut cx, "bot-0");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_QUATRO]);
        assert!(na_tela(&mut cx, "tarefa-do-bot") && na_tela(&mut cx, "abrir-tarefa-do-bot") && na_tela(&mut cx, "aprovar"));
        for esperado in
            [no_botao(PEDIDO_QUATRO, DecisaoAprovacaoDecisao::Aprovar), no_botao(PEDIDO_QUATRO, DecisaoAprovacaoDecisao::Negar), None]
        {
            cx.simulate_keystrokes("tab");
            assert_eq!(botao_com_o_teclado(&janela, &mut cx), esperado);
        }

        // "Abrir a tarefa" leva à tarefa que o bot roda, onde nada mais espera a pessoa.
        clicar(&mut cx, "abrir-tarefa-do-bot");
        esperar(&mut cx, &janela, "a primeira tarefa aberta de novo", |janela| {
            no_quadro(janela) == Some(AMBIENTE_UM) && id_da_tarefa_na_tela(janela) == Some(TAREFA_UM)
        });
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estado(janela, PEDIDO_TRES), Some(AprovacaoEstado::Pendente));
            assert_eq!(estado(janela, PEDIDO_QUATRO), Some(AprovacaoEstado::Pendente));
        });
        assert_eq!(decisoes(), vec![decisao_do(PEDIDO_UM), decisao_do(PEDIDO_DOIS)]);
    }

    #[gpui::test]
    fn o_aviso_de_uma_tarefa_que_o_app_nao_conhece_busca_a_tarefa_e_sem_ela_leva_a_conversa_do_bot(cx: &mut TestAppContext) {
        // A foto não traz tarefa nenhuma: o app só as conhece se buscar uma a uma.
        let existe = Arc::new(AtomicBool::new(false));
        let do_servidor = existe.clone();
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                let ambientes = [ambiente_de_mentira(AMBIENTE_UM, "Loja"), ambiente_de_mentira(AMBIENTE_DOIS, "Site")];
                foto_de_mentira(caminho, &ambientes, &[], true)
            },
            move |metodo, caminho| {
                if metodo != "GET" {
                    None
                } else if caminho == format!("/v1/tarefas/{TAREFA_UM}") && do_servidor.load(Ordering::SeqCst) {
                    Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_UM, "rodando")))
                } else if caminho == format!("/v1/tarefas/{TAREFA_DOIS}") {
                    Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_DOIS, "rodando")))
                } else if caminho == format!("/v1/tarefas/{TAREFA_TRES}") {
                    Some(RespostaFalsa::json(401, RECUSA_DO_TOKEN))
                } else {
                    None
                }
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);
        let buscas = |tarefa_id: &str| chegaram(&falso, &format!("GET /v1/tarefas/{tarefa_id} "));
        clicar(&mut cx, "ambiente-1");
        janela.read_with(&cx, |janela, _| assert_eq!(no_quadro(janela), Some(AMBIENTE_DOIS)));

        // O pedido de uma tarefa cujos eventos se perderam: o app sabe do pedido, não da tarefa.
        cx.deactivate_window();
        cx.run_until_parked();
        let pedido = pedido_de_tarefa(PEDIDO_UM, Some(TAREFA_UM), AprovacaoEstado::Pendente, 2);
        chegar_do_fluxo(&janela, &mut cx, Evento::AprovacaoPedida { aprovacao: pedido });
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
        let clique = || SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None };

        // A busca da tarefa falha: a pessoa vai à conversa do bot, que diz o que houve. O cartão
        // do pedido não está lá.
        cx.simulate_system_notification_response(clique());
        esperar(&mut cx, &janela, "a conversa do bot, sem a tarefa", |janela| {
            no_quadro(janela).is_none() && aviso_da_sessao(janela).is_some()
        });
        assert_eq!(buscas(TAREFA_UM), 1);
        assert!(na_tela(&mut cx, "enviar") && na_tela(&mut cx, "aviso-da-sessao"));
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "pedido-pendente") && !na_tela(&mut cx, "tarefa-aberta"));
        janela.read_with(&cx, |janela, _| {
            let sessao = aberta(janela).expect("sessão");
            assert_eq!(sessao.selecionado.as_deref(), Some(BOT_DE_MENTIRA));
            assert!(sessao.aprovacoes.tarefa_tem_pendente(TAREFA_UM) && coluna_no_app(janela, TAREFA_UM).is_none());
        });
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());

        // Agora o servidor entrega a tarefa: o mesmo clique a busca, e o quadro do ambiente dela
        // abre com ela e com o cartão do pedido.
        existe.store(true, Ordering::SeqCst);
        cx.simulate_system_notification_response(clique());
        esperar(&mut cx, &janela, "a tarefa aberta no quadro dela", |janela| {
            no_quadro(janela) == Some(AMBIENTE_UM)
                && tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
        });
        assert_eq!(buscas(TAREFA_UM), 2);
        janela.read_with(&cx, |janela, _| assert_eq!(coluna_no_app(janela, TAREFA_UM), Some(ColunaDaTarefa::Rodando)));
        assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "enviar"));
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);

        // Conhecida a tarefa, o clique seguinte não busca nada: ela já está aberta.
        cx.simulate_system_notification_response(clique());
        cx.run_until_parked();
        assert_eq!(buscas(TAREFA_UM), 2);
        janela.read_with(&cx, |janela, _| {
            assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela)), (Some(AMBIENTE_UM), Some(TAREFA_UM)))
        });

        // A tarefa que chega depois de a pessoa ir a outro lugar não a tira de lá.
        janela.update(&mut cx, |janela, cx| {
            janela.ir_a_tarefa(&credencial, TAREFA_DOIS, None, BOT_DE_MENTIRA, cx);
            janela.abrir_quadro(&credencial, AMBIENTE_DOIS.into(), cx);
        });
        esperar_fora(&mut cx, "a busca da segunda tarefa", || buscas(TAREFA_DOIS) == 1);
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| assert_eq!((no_quadro(janela), id_da_tarefa_na_tela(janela)), (Some(AMBIENTE_DOIS), None)));
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "tarefa-aberta"));

        // A recusa do token, também nesta busca, desfaz o pareamento.
        janela.update(&mut cx, |janela, cx| janela.ir_a_tarefa(&credencial, TAREFA_TRES, None, BOT_DE_MENTIRA, cx));
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
        assert_eq!(buscas(TAREFA_TRES), 1);
    }

    fn leitura_da_tarefa(janela: &Janela) -> &Leitura {
        &tarefa_na_tela(janela).expect("tarefa aberta").leitura
    }

    /// Rola a conversa da tarefa até o começo com a roda do mouse, como a pessoa faz para ler o que veio antes.
    fn rolar_a_tarefa_ao_comeco(cx: &mut VisualTestContext) {
        let lista = area(cx, "conversa-da-tarefa");
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: lista.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(1_000_000.))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_conversa_da_tarefa_carrega_as_mensagens_anteriores_e_so_desce_sozinha_com_a_pessoa_no_fim(cx: &mut TestAppContext) {
        // 52 mensagens, duas a mais do que cabe numa página.
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "concluida")], true)
            },
            |_, caminho| match caminho.strip_prefix(format!("/v1/tarefas/{TAREFA_UM}").as_str())? {
                "/mensagens" => Some(pagina_de_mentira(3..=52, true)),
                "/mensagens?antes=3" => Some(pagina_de_mentira(1..=2, false)),
                "/passagens" => Some(passagens_de_mentira(TAREFA_UM, 3)),
                _ => None,
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "tarefa-concluida-0");
        esperar(&mut cx, &janela, "a página mais recente da tarefa", |janela| {
            tarefa_carregada(janela, TAREFA_UM) && seqs_da_tarefa(janela).len() == limites::MENSAGENS_POR_PAGINA
        });
        janela.read_with(&cx, |janela, _| assert_eq!(seqs_da_tarefa(janela), (3..=52).collect::<Vec<_>>()));
        // A conversa abre no fim: não há por que descer.
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| assert!(no_fim(&leitura_da_tarefa(janela).rolagem)));
        assert!(!na_tela(&mut cx, "tarefa-descer"));

        // No começo estão o histórico e o botão que busca o que veio antes; o de descer aparece.
        rolar_a_tarefa_ao_comeco(&mut cx);
        assert!(na_tela(&mut cx, "tarefa-descer") && na_tela(&mut cx, "tarefa-carregar-anteriores"));
        let (lista, historico_na_tela) = (area(&mut cx, "conversa-da-tarefa"), area(&mut cx, "historico-da-tarefa"));
        assert!(lista.intersects(&historico_na_tela), "o histórico está à vista: {historico_na_tela:?} em {lista:?}");
        clicar(&mut cx, "tarefa-carregar-anteriores");
        esperar(&mut cx, &janela, "a página anterior na conversa", |janela| seqs_da_tarefa(janela).len() == 52);
        janela.read_with(&cx, |janela, _| {
            let aberta = tarefa_na_tela(janela).expect("tarefa aberta");
            assert_eq!(seqs_da_tarefa(janela), (1..=52).collect::<Vec<_>>(), "todas as mensagens, uma vez cada, em ordem");
            assert!(!aberta.conversa.tem_mais && !aberta.carregando_anteriores);
            // A leitura continua onde estava: no alto da lista está a mensagem que era a primeira,
            // depois do bloco do histórico e das duas que chegaram.
            assert_eq!(aberta.leitura.rolagem.top_item(), 3);
            assert_eq!(aviso_do_quadro(janela), None);
        });
        assert!(!na_tela(&mut cx, "tarefa-carregar-anteriores"), "sem mais nada antes, o botão some");
        assert_eq!(chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/mensagens?antes=3 ")), 1);

        // A mensagem que termina em outra tarefa não é desta conversa.
        let terminar = |cx: &mut VisualTestContext, tarefa_id: &str, seq: u64| {
            let mensagem = Mensagem { tarefa_id: Some(tarefa_id.into()), ..mensagem_da_tarefa(seq) };
            chegar_do_fluxo(&janela, cx, Evento::TarefaTurnoTerminado { tarefa_id: tarefa_id.into(), mensagem });
        };
        terminar(&mut cx, TAREFA_DOIS, 53);
        janela.read_with(&cx, |janela, _| assert!(seqs_da_tarefa(janela).len() == 52 && !leitura_da_tarefa(janela).novidade_abaixo));

        // A que chega nesta, com a pessoa lendo lá em cima, não rola nada: o botão de descer avisa.
        terminar(&mut cx, TAREFA_UM, 53);
        janela.read_with(&cx, |janela, _| {
            let leitura = leitura_da_tarefa(janela);
            assert_eq!(seqs_da_tarefa(janela).len(), 53);
            assert!(leitura.novidade_abaixo && !no_fim(&leitura.rolagem));
            assert_eq!(leitura.rolagem.top_item(), 3);
        });
        clicar(&mut cx, "tarefa-descer");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            let leitura = leitura_da_tarefa(janela);
            assert!(no_fim(&leitura.rolagem) && !leitura.novidade_abaixo);
        });
        assert!(!na_tela(&mut cx, "tarefa-descer"));

        // Com a pessoa no fim, o que chega leva a conversa junto.
        terminar(&mut cx, TAREFA_UM, 54);
        janela.read_with(&cx, |janela, _| {
            let leitura = leitura_da_tarefa(janela);
            assert_eq!(seqs_da_tarefa(janela).len(), 54);
            assert!(no_fim(&leitura.rolagem) && !leitura.novidade_abaixo);
        });
        assert!(!na_tela(&mut cx, "tarefa-descer"));
    }

    #[gpui::test]
    fn o_historico_da_tarefa_aberta_e_buscado_de_novo_quando_ela_muda_de_coluna_pela_resposta_e_pelo_evento(cx: &mut TestAppContext) {
        // O servidor de mentira lembra quantas passagens a primeira tarefa já fez.
        let passos = Arc::new(AtomicUsize::new(1));
        let (da_foto, das_rotas) = (passos.clone(), passos.clone());
        let falso = servidor_com_rotas(
            fluxo_parado,
            move |caminho| {
                let coluna = ["backlog", "pronta", "rodando"][da_foto.load(Ordering::SeqCst) - 1];
                let tarefas = [tarefa_de_mentira(TAREFA_UM, coluna), tarefa_de_mentira(TAREFA_DOIS, "concluida")];
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
            },
            move |metodo, caminho| {
                if caminho == format!("/v1/tarefas/{TAREFA_UM}/passagens") {
                    Some(passagens_de_mentira(TAREFA_UM, das_rotas.load(Ordering::SeqCst)))
                } else if metodo == "POST" && caminho == format!("/v1/tarefas/{TAREFA_UM}/mover") {
                    das_rotas.store(2, Ordering::SeqCst);
                    Some(RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_UM, "pronta")))
                } else {
                    None
                }
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let buscas = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/passagens "));
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| tarefa_carregada(janela, TAREFA_UM));
        janela.read_with(&cx, |janela, _| assert_eq!(historico(janela), ["Backlog · criada"]));
        assert_eq!(buscas(), 1);

        // Pela resposta: o fluxo de eventos deste servidor não conta nada, e só a resposta do
        // pedido diz que a tarefa mudou de coluna.
        clicar(&mut cx, "tarefa-por-na-fila");
        esperar(&mut cx, &janela, "a passagem para Pronta no histórico", |janela| historico(janela).len() == 2);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(historico(janela), ["Backlog · criada", "Pronta · movida pela pessoa"]);
            assert_eq!(coluna_no_app(janela, TAREFA_UM), Some(ColunaDaTarefa::Pronta));
        });
        assert_eq!(buscas(), 2);

        // Pelo evento: a fila chama a tarefa.
        let salvar = |cx: &mut VisualTestContext, tarefa_id: &str, mudar: &dyn Fn(&mut Tarefa)| {
            let mut tarefa = janela
                .read_with(cx, |janela, _| aberta(janela).and_then(|sessao| sessao.quadro.tarefa(tarefa_id).cloned()).expect("tarefa"));
            mudar(&mut tarefa);
            tarefa.atualizada_em += 1;
            chegar_do_fluxo(&janela, cx, Evento::TarefaSalva { tarefa });
        };
        passos.store(3, Ordering::SeqCst);
        salvar(&mut cx, TAREFA_UM, &|tarefa: &mut Tarefa| tarefa.coluna = ColunaDaTarefa::Rodando);
        esperar(&mut cx, &janela, "a passagem para Rodando no histórico", |janela| historico(janela).len() == 3);
        janela.read_with(&cx, |janela, _| assert_eq!(ultima_do_historico(janela).as_deref(), Some("Rodando · chamada pela fila")));
        assert_eq!(buscas(), 3);
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-parar"]);

        // O evento que não troca a coluna da tarefa, e a troca de coluna de outra, não pedem o histórico desta.
        salvar(&mut cx, TAREFA_UM, &|tarefa: &mut Tarefa| tarefa.titulo = "Outro título".into());
        salvar(&mut cx, TAREFA_DOIS, &|tarefa: &mut Tarefa| tarefa.coluna = ColunaDaTarefa::Falhou);
        janela.read_with(&cx, |janela, _| assert_eq!(coluna_no_app(janela, TAREFA_DOIS), Some(ColunaDaTarefa::Falhou)));
        assert_eq!(buscas(), 3);
    }

    #[gpui::test]
    fn a_resposta_de_uma_abertura_velha_e_descartada_e_o_aviso_de_eventos_perdidos_refaz_a_tarefa_aberta(cx: &mut TestAppContext) {
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                let tarefas = [tarefa_de_mentira(TAREFA_UM, "backlog"), tarefa_de_mentira(TAREFA_DOIS, "concluida")];
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
            },
            |_, caminho| {
                if caminho.ends_with("/passagens") {
                    Some(passagens_de_mentira(TAREFA_UM, 1))
                } else {
                    caminho.ends_with("/tarefas?arquivadas=1").then(|| RespostaFalsa::json(200, r#"{"tarefas":[]}"#))
                }
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);
        let mensagens = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/mensagens "));
        let passagens = || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/passagens "));

        // A pessoa abre a tarefa, volta às colunas e abre de novo: são duas aberturas.
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a primeira tarefa aberta", |janela| tarefa_carregada(janela, TAREFA_UM));
        let velha = abertura_na_tela(&janela, &mut cx);
        clicar(&mut cx, "voltar-ao-quadro");
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "a primeira tarefa aberta de novo", |janela| tarefa_carregada(janela, TAREFA_UM));
        let nova = abertura_na_tela(&janela, &mut cx);
        assert_ne!(velha, nova);
        assert_eq!((mensagens(), passagens()), (2, 2));

        // O que uma resposta traria: uma página com mais para trás e um pedido resolvido, e um histórico de duas passagens.
        let pagina = || ListaMensagens {
            mensagens: vec![mensagem_da_tarefa(7), mensagem_da_tarefa(8)],
            tem_mais: true,
            aprovacoes: Some(vec![Aprovacao {
                mensagem_id: "mensagem00000008".into(),
                ..pedido_de_tarefa(PEDIDO_UM, Some(TAREFA_UM), AprovacaoEstado::Aprovada, 2)
            }]),
        };
        let passagem = |seq: u64, para: ColunaDaTarefa, causa: &str| PassagemDaTarefa {
            id: format!("passagem0000000{seq}"),
            tarefa_id: TAREFA_UM.into(),
            seq,
            de: None,
            para,
            causa: causa.into(),
            mensagem_id: None,
            criada_em: seq,
        };
        let duas = || ListaPassagens {
            passagens: vec![passagem(1, ColunaDaTarefa::Backlog, "criada"), passagem(2, ColunaDaTarefa::Pronta, "pessoa")],
        };
        let como_abriu = |janela: &Janela| {
            let aberta_agora = tarefa_na_tela(janela).expect("tarefa aberta");
            assert!(aberta_agora.conversa.mensagens.is_empty() && !aberta_agora.conversa.tem_mais);
            assert_eq!((aberta_agora.carga_da_conversa, aberta_agora.carga_do_historico), (Carga::Pronta, Carga::Pronta));
            assert_eq!(historico(janela), ["Backlog · criada"]);
            assert!(aberta(janela).is_some_and(|sessao| sessao.aprovacoes.obter(PEDIDO_UM).is_none()));
            assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None));
        };

        // As respostas da abertura que fechou não mexem na de agora: nem a página, nem as
        // anteriores, nem o histórico, nem a falha.
        let pedido_do_historico = janela.read_with(&cx, |janela, _| tarefa_na_tela(janela).expect("tarefa aberta").pedido_do_historico);
        janela.update(&mut cx, |janela, cx| {
            janela.ao_receber_pagina_da_tarefa(&credencial, velha, TAREFA_UM, Ok(pagina()), cx);
            janela.ao_receber_anteriores_da_tarefa(&credencial, velha, TAREFA_UM, 7, Ok(pagina()), cx);
            janela.ao_receber_passagens(&credencial, velha, TAREFA_UM, pedido_do_historico, Ok(duas()), cx);
            janela.ao_receber_pagina_da_tarefa(&credencial, velha, TAREFA_UM, Err(ErroApi::Rede("caiu".into())), cx);
            janela.ao_receber_passagens(&credencial, velha, TAREFA_UM, pedido_do_historico, Err(ErroApi::Rede("caiu".into())), cx);
            // A resposta de outra tarefa, com a abertura desta, também não.
            janela.ao_receber_pagina_da_tarefa(&credencial, nova, TAREFA_DOIS, Ok(pagina()), cx);
            // E, do histórico, só vale a resposta do último pedido.
            janela.ao_receber_passagens(&credencial, nova, TAREFA_UM, pedido_do_historico - 1, Ok(duas()), cx);
            como_abriu(janela);
        });
        assert!(!na_tela(&mut cx, "tarefa-buscar-de-novo") && !na_tela(&mut cx, "pedido-resolvido"));

        // O servidor avisa que o app perdeu eventos: a conversa e o histórico da tarefa aberta são
        // pedidos de novo, e o que foi pedido antes do aviso deixa de valer.
        chegar_do_fluxo(&janela, &mut cx, Evento::Ressincronizar);
        esperar_fora(&mut cx, "a conversa e o histórico pedidos de novo", || (mensagens(), passagens()) == (3, 3));
        esperar(&mut cx, &janela, "a tarefa aberta, refeita", |janela| tarefa_carregada(janela, TAREFA_UM));
        let refeita = abertura_na_tela(&janela, &mut cx);
        assert_ne!(nova, refeita);
        janela.update(&mut cx, |janela, cx| {
            janela.ao_receber_pagina_da_tarefa(&credencial, nova, TAREFA_UM, Ok(pagina()), cx);
            janela.ao_receber_passagens(&credencial, nova, TAREFA_UM, pedido_do_historico, Ok(duas()), cx);
            como_abriu(janela);
        });

        // Com a abertura de agora, as mesmas respostas entram.
        let pedido_do_historico = janela.read_with(&cx, |janela, _| tarefa_na_tela(janela).expect("tarefa aberta").pedido_do_historico);
        janela.update(&mut cx, |janela, cx| {
            janela.ao_receber_pagina_da_tarefa(&credencial, refeita, TAREFA_UM, Ok(pagina()), cx);
            janela.ao_receber_passagens(&credencial, refeita, TAREFA_UM, pedido_do_historico, Ok(duas()), cx);
        });
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(seqs_da_tarefa(janela), [7, 8]);
            assert!(tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.conversa.tem_mais));
            assert_eq!(historico(janela), ["Backlog · criada", "Pronta · movida pela pessoa"]);
            let resolvido = aberta(janela).and_then(|sessao| sessao.aprovacoes.obter(PEDIDO_UM)).map(|aprovacao| aprovacao.estado);
            assert_eq!(resolvido, Some(AprovacaoEstado::Aprovada));
        });
        assert!(na_tela(&mut cx, "pedido-resolvido") && na_tela(&mut cx, "tarefa-carregar-anteriores"));

        // A lista de arquivadas também é de quem a pediu: a resposta de uma lista que a pessoa
        // fechou não entra na que ela abriu depois.
        let lista_aberta = |janela: &Janela| {
            let Some(Lugar::Quadro(aberto)) = aberta(janela).map(|sessao| &sessao.lugar) else { return None };
            aberto.arquivadas.as_ref().filter(|arquivadas| arquivadas.carga == Carga::Pronta).map(|arquivadas| arquivadas.abertura)
        };
        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "a lista de arquivadas", |janela| lista_aberta(janela).is_some());
        let lista_velha = janela.read_with(&cx, |janela, _| lista_aberta(janela)).expect("a lista aberta");
        clicar(&mut cx, "fechar-arquivadas");
        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "a lista de arquivadas, aberta de novo", |janela| lista_aberta(janela).is_some());
        let lista_nova = janela.read_with(&cx, |janela, _| lista_aberta(janela)).expect("a lista aberta de novo");
        assert_ne!(lista_velha, lista_nova);
        let arquivada = janela.read_with(&cx, |janela, _| {
            let tarefa = aberta(janela).and_then(|sessao| sessao.quadro.tarefa(TAREFA_DOIS)).cloned().expect("a segunda tarefa");
            Tarefa { titulo: "Arquivada".into(), arquivada_em: Some(9), ..tarefa }
        });
        janela.update(&mut cx, |janela, cx| {
            janela.ao_listar_arquivadas(&credencial, lista_velha, Ok(ListaTarefas { tarefas: vec![arquivada.clone()] }), cx);
            janela.ao_listar_arquivadas(&credencial, lista_velha, Err(ErroApi::Rede("caiu".into())), cx);
            assert_eq!(titulos_das_arquivadas(janela), Some(Vec::new()));
            janela.ao_listar_arquivadas(&credencial, lista_nova, Ok(ListaTarefas { tarefas: vec![arquivada.clone()] }), cx);
            assert_eq!(titulos_das_arquivadas(janela), Some(vec!["Arquivada".to_owned()]));
        });
    }

    #[gpui::test]
    fn com_a_busca_da_tarefa_falhando_o_painel_avisa_e_buscar_de_novo_pede_so_o_que_falhou(cx: &mut TestAppContext) {
        let (com_conversa, com_historico) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (da_conversa, do_historico) = (com_conversa.clone(), com_historico.clone());
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "backlog")], true)
            },
            move |_, caminho| match caminho.strip_prefix(format!("/v1/tarefas/{TAREFA_UM}").as_str())? {
                "/mensagens" if !da_conversa.load(Ordering::SeqCst) => Some(RespostaFalsa::json(404, NAO_ENCONTRADO)),
                "/passagens" if do_historico.load(Ordering::SeqCst) => Some(passagens_de_mentira(TAREFA_UM, 1)),
                _ => None,
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let pedidos_de = |o_que: &str| chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_UM}/{o_que} "));
        let cargas = |janela: &Janela| tarefa_na_tela(janela).map(|tarefa| (tarefa.carga_da_conversa, tarefa.carga_do_historico));

        // Nem a conversa nem o histórico vêm: o painel abre assim mesmo, diz e oferece buscar de novo.
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "as duas buscas falharam", |janela| cargas(janela) == Some((Carga::Falhou, Carga::Falhou)));
        assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "tarefa-sem-tudo") && na_tela(&mut cx, "tarefa-buscar-de-novo"));
        assert_eq!(botoes_da_tarefa(&mut cx), ["tarefa-por-na-fila", "tarefa-editar", "tarefa-arquivar"]);
        janela.read_with(&cx, |janela, _| assert_eq!((aviso_do_quadro(janela), aviso_da_sessao(janela)), (None, None)));
        assert_eq!((pedidos_de("mensagens"), pedidos_de("passagens")), (1, 1));

        // A conversa volta, o histórico ainda não: o botão pede os dois, e o aviso continua.
        com_conversa.store(true, Ordering::SeqCst);
        clicar(&mut cx, "tarefa-buscar-de-novo");
        esperar(&mut cx, &janela, "a conversa veio, o histórico não", |janela| cargas(janela) == Some((Carga::Pronta, Carga::Falhou)));
        assert_eq!((pedidos_de("mensagens"), pedidos_de("passagens")), (2, 2));
        assert!(na_tela(&mut cx, "tarefa-sem-tudo") && na_tela(&mut cx, "tarefa-buscar-de-novo"));

        // Agora só o histórico é pedido de novo; com ele, o aviso sai.
        com_historico.store(true, Ordering::SeqCst);
        clicar(&mut cx, "tarefa-buscar-de-novo");
        esperar(&mut cx, &janela, "o histórico veio", |janela| tarefa_carregada(janela, TAREFA_UM));
        assert_eq!((pedidos_de("mensagens"), pedidos_de("passagens")), (2, 3));
        janela.read_with(&cx, |janela, _| assert_eq!(historico(janela), ["Backlog · criada"]));
        assert!(!na_tela(&mut cx, "tarefa-sem-tudo") && !na_tela(&mut cx, "tarefa-buscar-de-novo"));

        // A lista de arquivadas que o servidor não entrega diz que não veio, e fechar volta à tarefa.
        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "a lista de arquivadas falhou", |janela| {
            let Some(Lugar::Quadro(aberto)) = aberta(janela).map(|sessao| &sessao.lugar) else { return false };
            aberto.arquivadas.as_ref().is_some_and(|arquivadas| arquivadas.carga == Carga::Falhou)
        });
        assert!(na_tela(&mut cx, "arquivadas") && na_tela(&mut cx, "arquivadas-sem-lista") && !na_tela(&mut cx, "arquivada-0"));
        assert_eq!(chegaram(&falso, &format!("GET /v1/ambientes/{AMBIENTE_UM}/tarefas?arquivadas=1 ")), 1);
        clicar(&mut cx, "fechar-arquivadas");
        assert!(na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "arquivadas"));
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_da_sessao(janela), None));
    }

    /// Abre o quadro num servidor de mentira que recusa o token numa rota de leitura.
    fn abrir_com_a_rota_recusada(
        recusada: fn(&str) -> bool,
        cx: &mut TestAppContext,
    ) -> (ServidorFalso, Entity<Janela>, VisualTestContext) {
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[tarefa_de_mentira(TAREFA_UM, "backlog")], true)
            },
            move |_, caminho| recusada(caminho).then(|| RespostaFalsa::json(401, RECUSA_DO_TOKEN)),
        );
        let (janela, cx) = abrir_o_quadro_no_falso(&falso, cx);
        (falso, janela, cx)
    }

    #[gpui::test]
    fn a_recusa_do_token_no_historico_da_tarefa_aberta_desfaz_o_pareamento(cx: &mut TestAppContext) {
        let (_falso, janela, mut cx) = abrir_com_a_rota_recusada(|caminho| caminho.ends_with("/passagens"), cx);
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    }

    #[gpui::test]
    fn a_recusa_do_token_na_conversa_da_tarefa_aberta_desfaz_o_pareamento(cx: &mut TestAppContext) {
        let (_falso, janela, mut cx) =
            abrir_com_a_rota_recusada(|caminho| caminho.contains("/v1/tarefas/") && caminho.ends_with("/mensagens"), cx);
        clicar(&mut cx, "tarefa-backlog-0");
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    }

    #[gpui::test]
    fn a_recusa_do_token_na_lista_de_arquivadas_desfaz_o_pareamento(cx: &mut TestAppContext) {
        let (falso, janela, mut cx) = abrir_com_a_rota_recusada(|caminho| caminho.ends_with("?arquivadas=1"), cx);
        clicar(&mut cx, "ver-arquivadas");
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
        assert_eq!(chegaram(&falso, &format!("GET /v1/ambientes/{AMBIENTE_UM}/tarefas?arquivadas=1 ")), 1);
    }

    // --- A tela de templates ----------------------------------------------------------------

    fn tela_de_templates(janela: &Janela) -> Option<&TelaDeTemplates> {
        aberta(janela)?.tela_de_templates()
    }

    fn do_template(janela: &Janela) -> Option<&FormularioDeTemplate> {
        tela_de_templates(janela)?.formulario.as_ref()
    }

    /// A tela de templates está aberta, na lista e sem formulário.
    fn na_lista_de_templates(janela: &Janela) -> bool {
        tela_de_templates(janela).is_some_and(|tela| tela.formulario.is_none())
    }

    /// O nome e as instruções de cada template que o app conhece, na ordem da lista.
    fn templates_no_app(janela: &Janela) -> Vec<(String, String)> {
        aberta(janela)
            .map(|sessao| sessao.quadro.templates().iter().map(|template| (template.nome.clone(), template.instrucoes.clone())).collect())
            .unwrap_or_default()
    }

    fn templates_no_servidor(credencial: &Credencial) -> Vec<Template> {
        Api::new().listar_templates(credencial).expect("templates no servidor").templates
    }

    /// O nome e as instruções do formulário de template, e os avisos que os campos mostram.
    fn texto_do_template(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> (String, String, ErrosTemplate) {
        cx.run_until_parked();
        janela.read_with(cx, |janela, cx| {
            let formulario = do_template(janela).expect("formulário de template");
            let campos = formulario.campos(cx);
            (campos.nome, campos.instrucoes, formulario.erros(cx))
        })
    }

    /// Os pedidos de decisão que chegaram ao servidor de mentira.
    fn decisoes_no_falso(falso: &ServidorFalso) -> Vec<String> {
        falso.pedidos().into_iter().map(|pedido| pedido.linha).filter(|linha| linha.starts_with("POST /v1/aprovacoes/")).collect()
    }

    /// Os três templates que o servidor traz de fábrica.
    const DE_FABRICA: usize = 3;

    #[gpui::test]
    fn a_tela_de_templates_cria_edita_so_o_que_mudou_e_apaga_no_servidor(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

        // O botão está no cabeçalho do quadro; a lista toma o lugar das colunas, e o cabeçalho fica.
        assert!(na_tela(&mut cx, "templates") && !na_tela(&mut cx, "novo-template") && na_tela(&mut cx, "coluna-backlog"));
        clicar(&mut cx, "templates");
        janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
        assert!(na_tela(&mut cx, "novo-template") && na_tela(&mut cx, "fechar-templates") && !na_tela(&mut cx, "coluna-backlog"));
        assert!(na_tela(&mut cx, "template-0") && na_tela(&mut cx, "template-2") && !na_tela(&mut cx, "template-3"));
        assert!(na_tela(&mut cx, "nova-tarefa") && na_tela(&mut cx, "ver-arquivadas"));

        // O formulário abre vazio; só o template que existe pode ser apagado.
        clicar(&mut cx, "novo-template");
        assert!(na_tela(&mut cx, "salvar-template") && na_tela(&mut cx, "cancelar-template") && !na_tela(&mut cx, "apagar-template"));
        assert!(!na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "template-0"));
        assert_eq!(texto_do_template(&janela, &mut cx), (String::new(), String::new(), ErrosTemplate::default()));

        // Sem nome, o aviso aparece no campo e nada sai do app.
        clicar(&mut cx, "salvar-template");
        assert_eq!(texto_do_template(&janela, &mut cx).2, ErrosTemplate { nome: Some(SEM_NOME.into()), instrucoes: None });
        assert!(na_tela(&mut cx, "aviso-do-nome-do-template") && !na_tela(&mut cx, "aviso-das-instrucoes-do-template"));
        janela.read_with(&cx, |janela, _| {
            assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none()));
            assert_eq!(aviso_do_quadro(janela), None);
        });
        assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);

        // O aviso acompanha o campo; Tab leva às instruções, onde Enter quebra a linha.
        cx.simulate_input("Escritor");
        assert!(!na_tela(&mut cx, "aviso-do-nome-do-template"));
        cx.simulate_keystrokes("tab");
        cx.simulate_input("Escreva o texto.");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("Seja breve.");
        assert_eq!(
            texto_do_template(&janela, &mut cx),
            ("Escritor".into(), "Escreva o texto.\nSeja breve.".into(), ErrosTemplate::default())
        );
        assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA, "nada saiu antes do Salvar");

        clicar(&mut cx, "salvar-template");
        esperar(&mut cx, &janela, "o template criado, na lista", |janela| {
            na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA + 1
        });
        let criados = templates_no_servidor(&credencial);
        assert_eq!(criados.len(), DE_FABRICA + 1);
        let criado = criados.last().expect("o template novo").clone();
        assert_eq!((criado.nome.as_str(), criado.instrucoes.as_str()), ("Escritor", "Escreva o texto.\nSeja breve."));
        assert!(na_tela(&mut cx, "template-3") && !na_tela(&mut cx, "salvar-template"));

        // Abrir o template traz o que ele tem; salvar sem mudar só fecha, sem pedido nenhum.
        clicar(&mut cx, "template-3");
        assert!(na_tela(&mut cx, "apagar-template") && !na_tela(&mut cx, "novo-template"));
        assert_eq!(
            texto_do_template(&janela, &mut cx),
            ("Escritor".into(), "Escreva o texto.\nSeja breve.".into(), ErrosTemplate::default())
        );
        clicar(&mut cx, "salvar-template");
        janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
        assert_eq!(templates_no_servidor(&credencial), criados, "nada mudou: nenhum pedido saiu");

        // Só o nome muda: as instruções que outro aparelho trocou no meio não são desfeitas.
        clicar(&mut cx, "template-3");
        let edicao = TemplateEdicao { nome: None, instrucoes: Some("Instruções de outro aparelho.".into()) };
        Api::new().editar_template(&credencial, &criado.id, &edicao).expect("edição de outro aparelho");
        esperar(&mut cx, &janela, "as instruções de outro aparelho", |janela| {
            templates_no_app(janela).get(DE_FABRICA).is_some_and(|(_, instrucoes)| instrucoes == "Instruções de outro aparelho.")
        });
        cx.simulate_keystrokes(&"backspace ".repeat("Escritor".len()));
        cx.simulate_input("Redator");
        cx.simulate_keystrokes("enter");
        esperar(&mut cx, &janela, "o template renomeado", |janela| {
            na_lista_de_templates(janela) && templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Redator")
        });
        let editados = templates_no_servidor(&credencial);
        assert_eq!(editados.len(), DE_FABRICA + 1);
        let editado = &editados[DE_FABRICA];
        assert_eq!((editado.id.as_str(), editado.nome.as_str()), (criado.id.as_str(), "Redator"));
        assert_eq!(editado.instrucoes, "Instruções de outro aparelho.", "só o nome foi mandado");

        // "Apagar template" apaga no servidor e volta à lista, sem frase.
        clicar(&mut cx, "template-3");
        clicar(&mut cx, "apagar-template");
        esperar(&mut cx, &janela, "o template apagado", |janela| {
            na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA
        });
        assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
        assert!(!na_tela(&mut cx, "template-3") && na_tela(&mut cx, "template-2") && na_tela(&mut cx, "novo-template"));

        // "Cancelar" fecha o formulário sem mandar nada, e "Fechar" volta às colunas.
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Não vai ficar");
        clicar(&mut cx, "cancelar-template");
        janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
        assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);
        clicar(&mut cx, "fechar-templates");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template"));
    }

    #[gpui::test]
    fn apagar_um_template_em_uso_vira_frase_o_formulario_fica_e_o_template_ainda_se_edita(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        let template: Template =
            enviar_direto(&credencial, "/v1/templates", &TemplateEntrada { nome: "Escritor".into(), instrucoes: Some("Escreva.".into()) });
        esperar(&mut cx, &janela, "o template novo", |janela| templates_no_app(janela).len() == DE_FABRICA + 1);
        let entrada = TarefaEntrada {
            bot_id: bot.id.clone(),
            template_id: Some(template.id.clone()),
            titulo: "Conferir".into(),
            descricao: None,
            prioridade: None,
        };
        let _tarefa: Tarefa = enviar_direto(&credencial, &format!("/v1/ambientes/{}/tarefas", ambiente.id), &entrada);

        clicar(&mut cx, "templates");
        clicar(&mut cx, "template-3");
        assert!(!na_tela(&mut cx, "aviso-do-quadro"));
        clicar(&mut cx, "apagar-template");
        esperar(&mut cx, &janela, "a frase da recusa", |janela| aviso_do_quadro(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(
                aviso_do_quadro(janela).as_deref(),
                Some("Há tarefa usando este template. Conclua ou arquive a tarefa, ou troque o template dela.")
            );
            // O formulário fica, pronto para outro pedido, com o que a pessoa tinha.
            assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none()));
        });
        assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "apagar-template") && na_tela(&mut cx, "salvar-template"));
        assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA + 1);

        // O template em uso se edita: o nome muda e a frase sai.
        cx.simulate_input("!");
        clicar(&mut cx, "salvar-template");
        esperar(&mut cx, &janela, "o nome novo", |janela| {
            na_lista_de_templates(janela) && templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Escritor!")
        });
        janela.read_with(&cx, |janela, _| assert_eq!(aviso_do_quadro(janela), None));
        assert_eq!(templates_no_servidor(&credencial)[DE_FABRICA].nome, "Escritor!");
    }

    #[gpui::test]
    fn template_de_outro_aparelho_aparece_muda_e_some_na_lista_aberta_e_o_apagado_fecha_o_formulario(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, _ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);
        clicar(&mut cx, "templates");
        assert!(!na_tela(&mut cx, "template-3"));

        // Um template criado por outro aparelho entra na lista aberta, e a mudança de nome também.
        let primeiro: Template =
            enviar_direto(&credencial, "/v1/templates", &TemplateEntrada { nome: "Escritor".into(), instrucoes: None });
        esperar(&mut cx, &janela, "o template de outro aparelho", |janela| templates_no_app(janela).len() == DE_FABRICA + 1);
        assert!(na_tela(&mut cx, "template-3") && !na_tela(&mut cx, "template-4"));
        let edicao = TemplateEdicao { nome: Some("Redator".into()), instrucoes: None };
        Api::new().editar_template(&credencial, &primeiro.id, &edicao).expect("edição de outro aparelho");
        esperar(&mut cx, &janela, "o nome novo na lista", |janela| {
            templates_no_app(janela).get(DE_FABRICA).is_some_and(|(nome, _)| nome == "Redator")
        });
        let segundo: Template = enviar_direto(&credencial, "/v1/templates", &TemplateEntrada { nome: "Tradutor".into(), instrucoes: None });
        esperar(&mut cx, &janela, "o segundo template", |janela| templates_no_app(janela).len() == DE_FABRICA + 2);
        assert!(na_tela(&mut cx, "template-4"));

        // O formulário aberto com um deles: apagar o outro não o fecha, e a lista encolhe.
        clicar(&mut cx, "template-3");
        cx.simulate_input("!");
        Api::new().apagar_template(&credencial, &segundo.id).expect("apagar em outro aparelho");
        esperar(&mut cx, &janela, "o outro template fora da lista", |janela| templates_no_app(janela).len() == DE_FABRICA + 1);
        janela.read_with(&cx, |janela, _| {
            assert!(do_template(janela).is_some_and(|formulario| formulario.template.as_ref().is_some_and(|t| t.id == primeiro.id)));
            assert_eq!(aviso_do_quadro(janela), None);
        });
        assert_eq!(texto_do_template(&janela, &mut cx).0, "Redator!", "o que a pessoa digitou continua no formulário");

        // Apagar o do formulário o fecha, com a frase, e a tela segue aberta na lista.
        Api::new().apagar_template(&credencial, &primeiro.id).expect("apagar em outro aparelho");
        esperar(&mut cx, &janela, "o formulário fechado pela frase", na_lista_de_templates);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_quadro(janela).as_deref(), Some(AVISO_DE_TEMPLATE_APAGADO));
            assert_eq!(templates_no_app(janela).len(), DE_FABRICA);
        });
        assert!(na_tela(&mut cx, "aviso-do-quadro") && na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));
        assert!(!na_tela(&mut cx, "template-3"));
    }

    #[gpui::test]
    fn esc_fecha_uma_camada_de_cada_vez_na_tela_de_templates_e_tab_passa_pelos_dois_campos(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

        clicar(&mut cx, "templates");
        // Na lista não há campo: o Tab não tem para onde ir.
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        clicar(&mut cx, "novo-template");
        cx.simulate_input("a");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("b");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("c");
        cx.simulate_keystrokes("shift-tab");
        cx.simulate_input("d");
        assert_eq!(texto_do_template(&janela, &mut cx), ("ac".into(), "bd".into(), ErrosTemplate::default()));

        // O primeiro Esc fecha o formulário, o segundo a tela, e nada foi salvo.
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| assert!(na_lista_de_templates(janela)));
        assert!(na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| {
            assert!(tela_de_templates(janela).is_none());
            assert_eq!(no_quadro(janela), Some(ambiente.id.as_str()));
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template"));
        assert_eq!(templates_no_servidor(&credencial).len(), DE_FABRICA);

        // "Arquivadas" e "Renomear", no cabeçalho, também tiram a tela da frente: o que a pessoa pediu fica à vista.
        clicar(&mut cx, "templates");
        clicar(&mut cx, "ver-arquivadas");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
        assert!(na_tela(&mut cx, "arquivadas") && !na_tela(&mut cx, "novo-template"));
        clicar(&mut cx, "fechar-arquivadas");
        clicar(&mut cx, "templates");
        clicar(&mut cx, "renomear-ambiente");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
        assert!(na_tela(&mut cx, "salvar-ambiente") && !na_tela(&mut cx, "novo-template"));
        cx.simulate_keystrokes("escape");

        // O clique num bot tira a tela da frente, e o quadro aberto de novo vem sem ela.
        clicar(&mut cx, "templates");
        clicar(&mut cx, "bot-0");
        janela.read_with(&cx, |janela, _| assert!(no_quadro(janela).is_none() && tela_de_templates(janela).is_none()));
        assert!(na_tela(&mut cx, "enviar") && !na_tela(&mut cx, "novo-template"));
        clicar(&mut cx, "ambiente-0");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template"));
    }

    #[gpui::test]
    fn o_template_criado_pela_tela_aparece_no_formulario_de_tarefa_e_vai_na_tarefa(cx: &mut TestAppContext) {
        let (_servidor, guardada, _bot, ambiente, janela, mut cx) = abrir_com_quadro(cx);
        let credencial = guardada.credencial();
        esperar(&mut cx, &janela, "os templates de fábrica", |janela| templates_no_app(janela).len() == DE_FABRICA);

        clicar(&mut cx, "templates");
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Escritor");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("Escreva.");
        clicar(&mut cx, "salvar-template");
        esperar(&mut cx, &janela, "o template criado", |janela| {
            na_lista_de_templates(janela) && templates_no_app(janela).len() == DE_FABRICA + 1
        });
        let template = templates_no_servidor(&credencial).pop().expect("o template criado");
        assert_eq!(template.nome, "Escritor");

        // "Nova tarefa", no cabeçalho, tira a tela de templates da frente e abre o formulário de tarefa.
        clicar(&mut cx, "nova-tarefa");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none() && da_tarefa(janela).is_some()));
        assert!(na_tela(&mut cx, "salvar-tarefa") && !na_tela(&mut cx, "novo-template"));
        // O "Sem template" e os quatro templates: o novo é o último.
        assert!(na_tela(&mut cx, "tarefa-template-4") && !na_tela(&mut cx, "tarefa-template-5"));
        clicar(&mut cx, "tarefa-template-4");
        assert_eq!(escolhas(&janela, &mut cx).1.as_deref(), Some(template.id.as_str()));
        cx.simulate_input("Conferir");
        clicar(&mut cx, "salvar-tarefa");
        esperar(&mut cx, &janela, "a tarefa criada", |janela| {
            sem_formulario(janela)
                && aberta(janela).is_some_and(|sessao| sessao.quadro.da_coluna(&ambiente.id, ColunaDaTarefa::Backlog).len() == 1)
        });
        let criadas = tarefas_no_servidor(&credencial, &ambiente);
        assert_eq!(criadas.len(), 1);
        assert_eq!(criadas[0].template_id.as_deref(), Some(template.id.as_str()));
    }

    #[gpui::test]
    fn o_clique_no_aviso_do_sistema_com_a_tela_de_templates_aberta_fecha_a_tela_e_leva_ao_pedido(cx: &mut TestAppContext) {
        let (_servidor, guardada, bot, janela, mut cx) = abrir_com_bot(cx, "Scout");
        let (api, credencial) = (Api::new(), guardada.credencial());
        let ambiente: Ambiente = enviar_direto(&credencial, "/v1/ambientes", &AmbienteEntrada { nome: "Loja".into() });
        esperar(&mut cx, &janela, "o ambiente na lateral", |janela| ambientes_conhecidos(janela) == 1);
        clicar(&mut cx, "ambiente-0");
        clicar(&mut cx, "templates");
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Não vai ficar");

        cx.deactivate_window();
        let tarefa = por_tarefa_na_fila(&credencial, &ambiente, &bot, "!comando uptime", None);
        esperar(&mut cx, &janela, "o pedido da tarefa conhecido", |janela| {
            coluna_no_app(janela, &tarefa.id) == Some(ColunaDaTarefa::Rodando)
                && aberta(janela).is_some_and(|sessao| sessao.aprovacoes.tarefa_tem_pendente(&tarefa.id))
        });
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");

        // O cartão fica na tarefa, que a tela de templates cobria: o clique a tira da frente.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
        esperar(&mut cx, &janela, "a tarefa aberta no lugar da tela de templates", |janela| {
            no_quadro(janela) == Some(ambiente.id.as_str())
                && tela_de_templates(janela).is_none()
                && tarefa_carregada(janela, &tarefa.id)
                && seqs_da_tarefa(janela).len() == 2
        });
        assert!(na_tela(&mut cx, "tarefa-aberta") && na_tela(&mut cx, "aprovar"));
        assert!(!na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));

        // O teclado ficou na janela: Enter e Espaço não decidem nada, e o pedido segue pendente.
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        cx.simulate_keystrokes("enter space enter");
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!(estados_dos_pedidos(janela), [AprovacaoEstado::Pendente]);
            assert!(aberta(janela).is_some_and(|sessao| sessao.decidindo.is_empty()));
        });
        assert_eq!(api.listar_aprovacoes(&credencial).expect("pendentes").aprovacoes.len(), 1);
        clicar(&mut cx, "aprovar");
        esperar_fora(&mut cx, "a tarefa concluída, no servidor", || coluna_no_servidor(&credencial, &tarefa) == ColunaDaTarefa::Concluida);
    }

    /// Um servidor de mentira com uma tarefa rodando e um pedido de aprovação pendente dela.
    fn falso_com_o_pedido_da_tarefa() -> ServidorFalso {
        servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                let tarefas = [tarefa_de_mentira(TAREFA_UM, "rodando")];
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
            },
            |metodo, caminho| {
                if metodo == "POST" && caminho == format!("/v1/aprovacoes/{PEDIDO_UM}") {
                    Some(RespostaFalsa::json(200, &pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "aprovada", 2)))
                } else if caminho == "/v1/aprovacoes" {
                    let pendente = pedido_de_tarefa_de_mentira(PEDIDO_UM, Some(TAREFA_UM), "pendente", 2);
                    Some(RespostaFalsa::json(200, &format!(r#"{{"aprovacoes":[{pendente}]}}"#)))
                } else if caminho == "/v1/bots" {
                    Some(bot_rodando_a_tarefa())
                } else {
                    caminho.ends_with("/tarefas?arquivadas=1").then(|| RespostaFalsa::json(200, r#"{"tarefas":[]}"#))
                }
            },
        )
    }

    #[gpui::test]
    fn ir_a_tarefa_ja_aberta_com_a_tela_de_templates_por_cima_nao_tira_o_teclado_do_campo_nem_gasta_a_leitura(cx: &mut TestAppContext) {
        let falso = falso_com_o_pedido_da_tarefa();
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);
        clicar(&mut cx, "tarefa-rodando-0");
        esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
            tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
        });
        // A leitura da tarefa ainda tem de descer ao fim, no primeiro desenho que a mostrar.
        let descendo = |janela: &Entity<Janela>, cx: &mut VisualTestContext| {
            cx.run_until_parked();
            janela.read_with(cx, |janela, _| leitura_da_tarefa(janela).rolando_ao_fim)
        };
        janela.update(&mut cx, |janela, cx| {
            let Tela::Sessao(sessao) = &mut janela.tela else { panic!("sem sessão") };
            let Lugar::Quadro(aberto) = &mut sessao.lugar else { panic!("sem quadro") };
            aberto.leitura_na_tela().expect("leitura da tarefa").rolando_ao_fim = true;
            // A tela abre no mesmo passo, antes de qualquer desenho: a tarefa não chega a ser vista.
            janela.abrir_templates(cx);
        });
        clicar(&mut cx, "novo-template");
        cx.simulate_input("a");
        cx.run_until_parked();
        // Com a tela por cima, a tarefa não é desenhada: o desenho que a levaria ao fim não aconteceu.
        assert!(descendo(&janela, &mut cx), "a leitura da tarefa que está escondida não é acertada");

        // Ir a uma tarefa que já está aberta, por baixo da tela, só traz o cartão: o teclado fica no campo.
        janela.update(&mut cx, |janela, cx| janela.ir_a_tarefa(&credencial, TAREFA_UM, None, BOT_DE_MENTIRA, cx));
        cx.run_until_parked();
        cx.simulate_input("b");
        assert_eq!(texto_do_template(&janela, &mut cx).0, "ab");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_some()));

        // Fechada a tela, a tarefa é desenhada e a leitura chega ao fim.
        cx.simulate_keystrokes("escape escape");
        assert!(!descendo(&janela, &mut cx), "a leitura desceu quando a tarefa voltou à tela");
    }

    #[gpui::test]
    fn o_evento_do_proprio_apagar_de_template_que_chega_antes_da_resposta_nao_vira_aviso_de_outro_aparelho(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(fluxo_parado, lista_com_o_revisar, |metodo, caminho| {
            (metodo == "DELETE" && caminho == format!("/v1/templates/{TEMPLATE_DE_MENTIRA}")).then(|| RespostaFalsa::json(204, ""))
        });
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);
        clicar(&mut cx, "templates");
        clicar(&mut cx, "template-0");

        // O clique em "Apagar template" e, antes de a resposta dele voltar, o evento do servidor.
        janela.update(&mut cx, |janela, cx| {
            janela.apagar_template(cx);
            let evento = Evento::TemplateApagado { template_id: TEMPLATE_DE_MENTIRA.into() };
            janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(evento)), cx);
            assert_eq!(aviso_do_quadro(janela), None);
            assert!(na_lista_de_templates(janela));
        });
        esperar_fora(&mut cx, "o pedido de apagar no servidor", || chegaram(&falso, "DELETE /v1/templates/") == 1);
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert_eq!((aviso_do_quadro(janela), templates_no_app(janela).len()), (None, 0));
            assert!(na_lista_de_templates(janela));
        });
        assert!(!na_tela(&mut cx, "aviso-do-quadro") && !na_tela(&mut cx, "template-0"));
    }

    #[gpui::test]
    fn o_clique_no_aviso_com_a_tarefa_do_pedido_ja_aberta_por_baixo_da_tela_de_templates_traz_a_tarefa_de_volta(cx: &mut TestAppContext) {
        let falso = falso_com_o_pedido_da_tarefa();
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "tarefa-rodando-0");
        esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
            tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
        });
        // A tela de templates cobre a tarefa, e a janela sai da frente quando um segundo pedido chega.
        clicar(&mut cx, "templates");
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Não vai ficar");
        cx.deactivate_window();
        let pedido = pedido_de_tarefa(PEDIDO_DOIS, Some(TAREFA_UM), AprovacaoEstado::Pendente, 5);
        chegar_do_fluxo(&janela, &mut cx, Evento::AprovacaoPedida { aprovacao: pedido });
        let avisos = cx.shown_system_notifications();
        assert_eq!(avisos.len(), 1, "um pedido, um aviso: {avisos:?}");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());

        // A tarefa do pedido já estava aberta, por baixo: o clique tira a tela da frente e traz os cartões.
        cx.simulate_system_notification_response(SystemNotificationResponse { tag: avisos[0].tag.clone(), action_id: None });
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert!(tela_de_templates(janela).is_none());
            assert_eq!(id_da_tarefa_na_tela(janela), Some(TAREFA_UM));
        });
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM, PEDIDO_DOIS]);
        assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "tarefa-aberta") && !na_tela(&mut cx, "salvar-template"));
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        cx.simulate_keystrokes("enter space");
        cx.run_until_parked();
        assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new(), "o aviso só traz a pessoa ao cartão");
    }

    #[gpui::test]
    fn a_tarefa_buscada_antes_de_a_pessoa_abrir_ou_fechar_a_tela_de_templates_nao_a_leva_para_outro_lugar(cx: &mut TestAppContext) {
        let falso = servidor_com_rotas(
            fluxo_parado,
            |caminho| {
                let tarefas = [tarefa_de_mentira(TAREFA_UM, "backlog")];
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &tarefas, true)
            },
            |metodo, caminho| {
                (metodo == "GET" && caminho == format!("/v1/tarefas/{TAREFA_DOIS}"))
                    .then(|| RespostaFalsa::json(200, &tarefa_de_mentira(TAREFA_DOIS, "backlog")))
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);

        // A tarefa que o app não conhece é buscada, e a pessoa abre a tela de templates antes da resposta.
        janela.update(&mut cx, |janela, cx| {
            janela.ir_a_tarefa(&credencial, TAREFA_DOIS, None, BOT_DE_MENTIRA, cx);
            janela.abrir_templates(cx);
        });
        esperar_fora(&mut cx, "a busca da tarefa", || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_DOIS} ")) == 1);
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert!(na_lista_de_templates(janela), "a resposta não tira a pessoa de onde ela foi");
            assert_eq!(id_da_tarefa_na_tela(janela), None);
        });
        assert!(na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "tarefa-aberta"));

        // Com a tela aberta, outra busca, e a pessoa fecha a tela antes da resposta: fica nas colunas.
        janela.update(&mut cx, |janela, cx| {
            janela.ir_a_tarefa(&credencial, TAREFA_DOIS, None, BOT_DE_MENTIRA, cx);
            janela.fechar_templates(cx);
        });
        esperar_fora(&mut cx, "a segunda busca da tarefa", || chegaram(&falso, &format!("GET /v1/tarefas/{TAREFA_DOIS} ")) == 2);
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| {
            assert!(tela_de_templates(janela).is_none());
            assert_eq!(id_da_tarefa_na_tela(janela), None);
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "tarefa-aberta"));
    }

    #[gpui::test]
    fn o_formulario_de_template_manda_um_pedido_de_cada_vez(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(fluxo_parado, lista_com_o_revisar, |metodo, caminho| match (metodo, caminho) {
            ("POST", "/v1/templates") => Some(RespostaFalsa::json(201, TEMPLATE_NOVO)),
            ("DELETE", _) => Some(RespostaFalsa::json(204, "")),
            _ => None,
        });
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "templates");
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Novo");

        // Dois "Salvar" seguidos, antes da resposta do primeiro: só um pedido sai.
        janela.update(&mut cx, |janela, cx| {
            janela.salvar_template(cx);
            janela.salvar_template(cx);
        });
        esperar_fora(&mut cx, "o pedido de criar", || chegaram(&falso, "POST /v1/templates ") >= 1);
        esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
        assert_eq!(chegaram(&falso, "POST /v1/templates "), 1);

        // "Apagar" duas vezes, e um "Salvar" no meio, com o primeiro ainda sem resposta: só o apagar sai, uma vez.
        clicar(&mut cx, "template-0");
        janela.update(&mut cx, |janela, cx| {
            janela.apagar_template(cx);
            janela.apagar_template(cx);
            janela.salvar_template(cx);
        });
        esperar_fora(&mut cx, "o pedido de apagar", || chegaram(&falso, "DELETE /v1/templates/") >= 1);
        esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
        assert_eq!((chegaram(&falso, "DELETE /v1/templates/"), chegaram(&falso, "PATCH /v1/templates/")), (1, 0));
    }

    #[gpui::test]
    fn com_a_tela_de_templates_sobre_a_tarefa_aberta_o_cartao_perde_os_botoes_e_volta_com_eles(cx: &mut TestAppContext) {
        let falso = falso_com_o_pedido_da_tarefa();
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        esperar(&mut cx, &janela, "o pedido pendente", |janela| estados_dos_pedidos(janela) == [AprovacaoEstado::Pendente]);
        clicar(&mut cx, "tarefa-rodando-0");
        esperar(&mut cx, &janela, "a tarefa aberta", |janela| {
            tarefa_na_tela(janela).is_some_and(|tarefa| tarefa.tarefa_id == TAREFA_UM && tarefa.carga_da_conversa == Carga::Pronta)
        });
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
        assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "negar"));

        // Com a tela de templates por cima, os cartões saem da tela e ficam sem botão: nem Tab,
        // nem Enter, nem Espaço decidem o que a pessoa não vê.
        clicar(&mut cx, "templates");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        assert!(!na_tela(&mut cx, "aprovar") && !na_tela(&mut cx, "negar") && !na_tela(&mut cx, "tarefa-aberta"));
        cx.simulate_keystrokes("tab enter tab space");
        cx.run_until_parked();
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        // No formulário, o Tab fica entre os dois campos, e Enter no nome só tenta salvar.
        clicar(&mut cx, "novo-template");
        cx.simulate_keystrokes("tab tab tab");
        cx.run_until_parked();
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), None);
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new(), "sem cartão na tela, nada se decide");

        // Esc fecha o formulário, depois a tela; a tarefa aberta e os botões estão onde estavam.
        cx.simulate_keystrokes("escape");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        cx.simulate_keystrokes("escape");
        janela.read_with(&cx, |janela, _| {
            assert!(tela_de_templates(janela).is_none());
            assert_eq!(id_da_tarefa_na_tela(janela), Some(TAREFA_UM));
        });
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
        assert!(na_tela(&mut cx, "aprovar") && na_tela(&mut cx, "tarefa-aberta"));
        cx.simulate_keystrokes("tab");
        assert_eq!(botao_com_o_teclado(&janela, &mut cx), Some((PEDIDO_UM.to_owned(), DecisaoAprovacaoDecisao::Aprovar)));

        // "Fechar", na lista, faz o mesmo que o Esc.
        clicar(&mut cx, "templates");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), Vec::<String>::new());
        clicar(&mut cx, "fechar-templates");
        assert_eq!(pedidos_com_botoes(&janela, &mut cx), [PEDIDO_UM]);
        assert!(na_tela(&mut cx, "aprovar"));
        assert_eq!(decisoes_no_falso(&falso), Vec::<String>::new());
    }

    const TEMPLATE_NOVO: &str = r#"{"id":"templatetemplat9","nome":"Novo","instrucoes":"","criadoEm":1,"atualizadoEm":1}"#;

    fn template_de_mentira(id: &str, nome: &str) -> Template {
        Template { id: id.into(), nome: nome.into(), instrucoes: String::new(), criado_em: 1, atualizado_em: 1 }
    }

    /// A abertura do formulário de template que está na tela.
    fn abertura_do_template(janela: &Entity<Janela>, cx: &mut VisualTestContext) -> u64 {
        cx.run_until_parked();
        janela.read_with(cx, |janela, _| do_template(janela).expect("formulário de template").abertura)
    }

    /// A lista de templates de um servidor de mentira que tem só o "Revisar".
    fn lista_com_o_revisar(caminho: &str) -> RespostaFalsa {
        if caminho == "/v1/templates" {
            let template =
                format!(r#"{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":1}}"#);
            return RespostaFalsa::json(200, &format!(r#"{{"templates":[{template}]}}"#));
        }
        foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
    }

    #[gpui::test]
    fn a_resposta_que_chega_depois_de_sair_da_tela_vale_para_o_quadro_e_nao_reabre_nem_mexe_no_formulario(cx: &mut TestAppContext) {
        let falso =
            servidor_com_quadro(fluxo_parado, |caminho| foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true));
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);
        let pedido_de = |abertura| PedidoDeTemplate { credencial: credencial.clone(), abertura, revisao: 0 };

        // O pedido do formulário saiu, e a pessoa deixou a tela antes da resposta: Esc e Esc.
        clicar(&mut cx, "templates");
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Novo");
        let velha = abertura_do_template(&janela, &mut cx);
        cx.simulate_keystrokes("escape escape");
        janela.read_with(&cx, |janela, _| assert!(tela_de_templates(janela).is_none()));
        janela.update(&mut cx, |janela, cx| {
            janela.ao_salvar_template(&pedido_de(velha), Ok(template_de_mentira("templatetemplat9", "Novo")), cx)
        });
        cx.run_until_parked();
        // A resposta entrou no quadro, mas não reabriu a tela que a pessoa deixou.
        janela.read_with(&cx, |janela, _| {
            assert!(tela_de_templates(janela).is_none());
            assert_eq!(templates_no_app(janela), [("Novo".to_owned(), String::new())]);
        });
        assert!(na_tela(&mut cx, "coluna-backlog") && !na_tela(&mut cx, "novo-template") && !na_tela(&mut cx, "salvar-template"));

        // Outro pedido a caminho: a pessoa fecha o formulário, abre outro e começa a digitar.
        clicar(&mut cx, "templates");
        clicar(&mut cx, "novo-template");
        let anterior = abertura_do_template(&janela, &mut cx);
        clicar(&mut cx, "cancelar-template");
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Digitando");
        assert_ne!(abertura_do_template(&janela, &mut cx), anterior);
        let intacto = |janela: &Entity<Janela>, cx: &mut VisualTestContext| {
            assert_eq!(texto_do_template(janela, cx), ("Digitando".into(), String::new(), ErrosTemplate::default()));
            janela.read_with(cx, |janela, _| {
                assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none() && formulario.template.is_none()));
                assert_eq!(aviso_do_quadro(janela), None);
            });
        };

        // A falha do pedido velho não põe frase no formulário novo.
        janela.update(&mut cx, |janela, cx| janela.ao_salvar_template(&pedido_de(anterior), Err(ErroApi::Prazo), cx));
        cx.run_until_parked();
        intacto(&janela, &mut cx);
        // O acerto dele entra no quadro e não fecha o formulário novo.
        janela.update(&mut cx, |janela, cx| {
            janela.ao_salvar_template(&pedido_de(anterior), Ok(template_de_mentira("templatetemplat8", "Outro")), cx);
        });
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| assert_eq!(templates_no_app(janela).len(), 2));
        intacto(&janela, &mut cx);
        // O apagar que volta depois também só vale para o quadro.
        janela.update(&mut cx, |janela, cx| janela.depois_de_apagar_template(&pedido_de(anterior), "templatetemplat8", Ok(()), cx));
        cx.run_until_parked();
        janela.read_with(&cx, |janela, _| assert_eq!(templates_no_app(janela).len(), 1));
        intacto(&janela, &mut cx);
        assert!(na_tela(&mut cx, "salvar-template"));
    }

    #[gpui::test]
    fn a_resposta_de_um_pedido_que_o_fluxo_ja_passou_na_frente_nao_desfaz_o_que_o_fluxo_trouxe(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(fluxo_parado, lista_com_o_revisar, |metodo, caminho| match (metodo, caminho) {
            ("PATCH", _) => {
                let corpo =
                    format!(r#"{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Do pedido","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":2}}"#);
                Some(RespostaFalsa::json(200, &corpo))
            }
            ("POST", "/v1/templates") => Some(RespostaFalsa::json(201, TEMPLATE_NOVO)),
            _ => None,
        });
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        let credencial = credencial_da(&janela, &mut cx);
        let do_outro_aparelho = Template {
            id: TEMPLATE_DE_MENTIRA.into(),
            nome: "Do outro aparelho".into(),
            instrucoes: "Revise.".into(),
            criado_em: 1,
            atualizado_em: 3,
        };
        clicar(&mut cx, "templates");
        clicar(&mut cx, "template-0");
        cx.simulate_keystrokes(&"backspace ".repeat("Revisar".len()));
        cx.simulate_input("Do pedido");

        // O clique em "Salvar" e, antes de a resposta dele voltar, o evento de outro aparelho: o
        // evento é mais novo, e a resposta, pedida antes dele, não o desfaz.
        janela.update(&mut cx, |janela, cx| {
            janela.salvar_template(cx);
            janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(Evento::TemplateSalvo { template: do_outro_aparelho })), cx);
        });
        esperar_fora(&mut cx, "o pedido de editar no servidor", || chegaram(&falso, "PATCH /v1/templates/") == 1);
        esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
        janela.read_with(&cx, |janela, _| {
            assert_eq!(templates_no_app(janela), [("Do outro aparelho".to_owned(), "Revise.".to_owned())]);
        });

        // O mesmo para um template criado: o evento do próprio template chegou antes da resposta.
        clicar(&mut cx, "novo-template");
        cx.simulate_input("Novo");
        let do_fluxo = template_de_mentira("templatetemplat9", "Do fluxo");
        janela.update(&mut cx, |janela, cx| {
            janela.salvar_template(cx);
            janela.do_fluxo(&credencial, DoFluxo::Sinal(Sinal::Evento(Evento::TemplateSalvo { template: do_fluxo })), cx);
        });
        esperar_fora(&mut cx, "o pedido de criar no servidor", || chegaram(&falso, "POST /v1/templates ") == 1);
        esperar(&mut cx, &janela, "o formulário fechado pela resposta", na_lista_de_templates);
        janela.read_with(&cx, |janela, _| {
            let nomes: Vec<_> = templates_no_app(janela).into_iter().map(|(nome, _)| nome).collect();
            assert_eq!(nomes, ["Do outro aparelho", "Do fluxo"]);
        });
    }

    #[gpui::test]
    fn a_recusa_do_servidor_vira_frase_no_formulario_de_template_e_a_do_token_desfaz_o_pareamento(cx: &mut TestAppContext) {
        let falso = servidor_com_pedidos(
            fluxo_parado,
            |caminho| {
                if caminho == "/v1/templates" {
                    return RespostaFalsa::json(
                        200,
                        &format!(
                            r#"{{"templates":[{{"id":"{TEMPLATE_DE_MENTIRA}","nome":"Revisar","instrucoes":"Revise.","criadoEm":1,"atualizadoEm":1}}]}}"#
                        ),
                    );
                }
                foto_de_mentira(caminho, &[ambiente_de_mentira(AMBIENTE_UM, "Loja")], &[], true)
            },
            |metodo, caminho| match (metodo, caminho) {
                ("POST", "/v1/templates") => Some(RespostaFalsa::json(400, r#"{"erro":"dados_invalidos"}"#)),
                ("PATCH", _) => Some(RespostaFalsa::json(404, NAO_ENCONTRADO)),
                ("DELETE", _) => Some(RespostaFalsa::json(401, r#"{"erro":"nao_autenticado"}"#)),
                _ => None,
            },
        );
        let (janela, mut cx) = abrir_o_quadro_no_falso(&falso, cx);
        clicar(&mut cx, "templates");

        clicar(&mut cx, "novo-template");
        cx.simulate_input("Novo");
        clicar(&mut cx, "salvar-template");
        esperar(&mut cx, &janela, "a frase do 400", |janela| aviso_do_quadro(janela).is_some());
        janela.read_with(&cx, |janela, _| {
            assert_eq!(aviso_do_quadro(janela).as_deref(), Some("O servidor não aceitou os dados. Confira os campos e tente de novo."));
            assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none()));
        });
        assert_eq!(texto_do_template(&janela, &mut cx).0, "Novo");
        cx.simulate_keystrokes("escape");

        clicar(&mut cx, "template-0");
        cx.simulate_input("!");
        clicar(&mut cx, "salvar-template");
        esperar(&mut cx, &janela, "a frase do 404", |janela| {
            aviso_do_quadro(janela).is_some_and(|frase| frase.starts_with("O servidor não achou"))
        });
        janela.read_with(&cx, |janela, _| assert!(do_template(janela).is_some_and(|formulario| formulario.pedido.is_none())));
        assert!(na_tela(&mut cx, "salvar-template") && na_tela(&mut cx, "apagar-template"));

        // A recusa do token, no apagar, desfaz o pareamento como em qualquer outro pedido.
        clicar(&mut cx, "apagar-template");
        esperar(&mut cx, &janela, "de volta ao pareamento", |janela| aberta(janela).is_none());
    }
}
