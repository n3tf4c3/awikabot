//! O quadro de tarefas na janela: a seção "Ambientes" da lateral e, no lugar da conversa, as
//! colunas do ambiente aberto, com o cartão de cada tarefa. Os formulários, a tarefa aberta com
//! arquivadas e as telas de templates e de rotinas ficam nos submódulos ao lado.
//!
//! O que o quadro guarda e as regras de quem vence entre a foto, o fluxo e as respostas ficam em
//! `awikabot_cliente::quadro`, sem GPUI; as regras dos formulários, em
//! `awikabot_cliente::formulario_tarefa`. Aqui estão a busca da foto, com a nova tentativa quando
//! ela falha, o lugar que o quadro ocupa na janela, os pedidos dos cartões e o desenho das colunas.

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::aprovacoes::Aprovacoes;
use awikabot_cliente::contrato::{ColunaDaTarefa, Esteira, PassagemDaTarefa, Tarefa};
use awikabot_cliente::conversa::Conversa;
use awikabot_cliente::quadro::{
    Acao, EfeitoNoQuadro, Foto, SERVIDOR_ANTERIOR, Selo, Suporte, buscar_foto, mensagem_da_recusa, valor_da_coluna,
};
use awikabot_cliente::recarga::Carga;
use gpui::{App, Context, FocusHandle, Focusable, SharedString, div, prelude::*, px};

use super::{Janela, Leitura, SessaoAberta, Tela, botao, e_o_cartao, posicao_na_conversa, texto_pequeno};
use crate::tema;

pub(super) mod arraste;
mod canal;
pub(super) mod delegar;
mod formularios;
mod rotinas;
mod tarefa;
mod templates;
#[cfg(test)]
mod testes;

use canal::TelaDoCanal;
pub(super) use formularios::FormularioDoQuadro;
pub(super) use rotinas::TelaDeRotinas;
pub(super) use templates::TelaDeTemplates;

/// O que a área central mostra quando não há formulário de bot nem tela "Motores" por cima.
pub(super) enum Lugar {
    /// A conversa do bot selecionado.
    Conversa,
    /// Numa caixa: com a tarefa aberta e a lista de arquivadas, é muito maior que a outra variante.
    Quadro(Box<QuadroAberto>),
}

/// O quadro de um ambiente, aberto no lugar da conversa. O bot selecionado e o rascunho dele não
/// mudam enquanto isso: voltar cai na mesma conversa. No lugar das colunas pode estar uma tarefa
/// aberta, e por cima das duas, a lista de arquivadas. Por cima de tudo, a tela de templates ou a
/// de rotinas, uma de cada vez.
pub(super) struct QuadroAberto {
    pub(super) ambiente_id: String,
    /// A tarefa aberta pelo cartão dela, no lugar das colunas.
    tarefa: Option<TarefaAberta>,
    /// A lista de arquivadas, por cima da tarefa aberta e das colunas.
    arquivadas: Option<Arquivadas>,
    /// A tela de templates, por cima de tudo o que o quadro mostra. Mora aqui para sair junto com
    /// o quadro: quem vai a um bot ou a outro ambiente a deixa para trás.
    templates: Option<TelaDeTemplates>,
    /// A tela de rotinas, no mesmo lugar da de templates: abrir uma fecha a outra.
    rotinas: Option<TelaDeRotinas>,
    /// O canal de trabalho deste ambiente. Assim como templates e rotinas, cobre as colunas.
    canal: Option<TelaDoCanal>,
}

impl QuadroAberto {
    fn novo(ambiente_id: String) -> Self {
        Self { ambiente_id, tarefa: None, arquivadas: None, templates: None, rotinas: None, canal: None }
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

/// A lista de arquivadas do ambiente aberto: só de leitura, buscada a cada abertura e paginada
/// sob demanda. O fluxo de eventos não a mantém.
struct Arquivadas {
    /// Qual abertura é esta: a lista pedida por outra abertura não entra nesta.
    abertura: u64,
    carga: Carga,
    tarefas: Vec<Tarefa>,
    /// Há página seguinte no servidor além da última tarefa carregada.
    tem_mais: bool,
    /// O pedido da próxima página já saiu e ainda não voltou.
    carregando_mais: bool,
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

/// De onde saiu um pedido sobre uma tarefa, e a revisão dela lida antes de ele sair.
struct PedidoDeTarefa {
    tentativa: u64,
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

    /// Tira a tela de rotinas da frente, com o formulário que ela tiver, como a de templates.
    /// Devolve `true` se ela estava aberta.
    pub(super) fn sair_da_tela_de_rotinas(&mut self) -> bool {
        let Lugar::Quadro(aberto) = &mut self.lugar else { return false };
        if aberto.rotinas.take().is_none() {
            return false;
        }
        self.aberturas_de_tarefa += 1;
        self.aviso_do_quadro = None;
        true
    }

    /// Tira da frente as telas do cabeçalho do quadro. Devolve `true`
    /// se uma delas estava aberta.
    pub(super) fn sair_das_telas_do_cabecalho(&mut self) -> bool {
        let templates = self.sair_da_tela_de_templates();
        let rotinas = self.sair_da_tela_de_rotinas();
        self.sair_da_tela_do_canal() || templates || rotinas
    }

    /// A tela de rotinas, quando aberta no quadro.
    pub(super) fn tela_de_rotinas(&self) -> Option<&TelaDeRotinas> {
        match &self.lugar {
            Lugar::Quadro(aberto) => aberto.rotinas.as_ref(),
            Lugar::Conversa => None,
        }
    }

    /// Há uma tela, ou um formulário, por cima do que escolhe os cartões de aprovação com botões e
    /// da leitura da tarefa aberta: a lista "Precisa de você", a tela "Motores", o formulário de
    /// bot, o do quadro ou a tela de templates ou de rotinas. O que está por baixo não está na tela, e ninguém
    /// decide o que não vê.
    pub(super) fn com_algo_por_cima(&self) -> bool {
        self.expo.is_some()
            || self.pendencias.is_some()
            || self.formulario.is_some()
            || self.motores.is_some()
            || self.google.is_some()
            || self.formulario_do_quadro.is_some()
            || self.tela_de_templates().is_some()
            || self.tela_de_rotinas().is_some()
            || self.tela_do_canal().is_some()
    }

    /// A tarefa está aberta e à vista: é a que foi aberta pelo cartão, sem a lista de arquivadas
    /// nem outra tela por cima. Só nela a pessoa aprova uma entrega.
    fn entrega_a_vista(&self, tarefa: &Tarefa) -> bool {
        let Lugar::Quadro(aberto) = &self.lugar else { return false };
        !self.com_algo_por_cima()
            && aberto.tarefa_com_botoes().is_some_and(|aberta| {
                aberta.tarefa_id == tarefa.id
                    && aberta.carga_da_conversa == Carga::Pronta
                    && aberta.carga_do_historico == Carga::Pronta
                    && awikabot_cliente::quadro::entrega_carregada(tarefa, &aberta.passagens, &aberta.conversa.mensagens)
            })
    }

    /// Para onde o teclado vai quando o que estava por cima fecha: o primeiro campo do formulário
    /// de template, de rotina ou do quadro, se há um aberto; senão o campo de mensagem, na conversa, ou a
    /// própria janela, no quadro, que não tem campo.
    pub(super) fn foco_do_lugar(&self, da_janela: &FocusHandle, cx: &App) -> FocusHandle {
        let da_tela = self
            .tela_de_templates()
            .and_then(|templates| templates.campos().first().copied())
            .or_else(|| self.tela_de_rotinas().and_then(|rotinas| rotinas.campos().first().copied()))
            .or_else(|| self.tela_do_canal().and_then(TelaDoCanal::campo));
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

pub(super) fn cor_do_selo(selo: &Selo) -> gpui::Rgba {
    match selo {
        Selo::EsperaAprovacao => tema::estado_de_aviso(),
        Selo::Rodando | Selo::AguardaParecer => tema::texto_secundario(),
        // A revisão que parou na pessoa chama por ela como o pedido de aprovação.
        Selo::EsperaVoce => tema::estado_de_aviso(),
        // As mesmas cores da resposta que falhou e da que foi interrompida, na conversa.
        Selo::Desfecho(desfecho) if matches!(desfecho.as_str(), "falhou" | "login_claude" | "chave_claude" | "formato_skill") => {
            tema::estado_de_erro()
        }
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
        if !sessao.recarga_do_quadro.vale(rodada) {
            return;
        }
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
        // A foto não avisa de revisão nenhuma, mas a tarefa que deixou de esperar a pessoa leva o aviso dela.
        self.recolher_avisos_de_revisao_vencidos(cx);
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
    pub(super) fn abrir_quadro(&mut self, credencial: &Credencial, ambiente_id: String, cx: &mut Context<Self>) {
        if self.sessao_de(credencial).is_none() {
            return;
        }
        self.fechar_formulario(cx);
        self.fechar_motores(cx);
        self.fechar_google(cx);
        self.fechar_formulario_do_quadro(cx);
        self.fechar_pendencias(cx);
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
        if sessao.formulario.is_none() && sessao.motores.is_none() && sessao.formulario_do_quadro.is_none() && sessao.pendencias.is_none() {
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

    /// Entre desenhar o botão e receber o clique, o fluxo pode ter trazido outra tentativa.
    fn acionar_botao_da_tarefa(&mut self, tarefa_id: &str, tentativa: u64, acao: Acao, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.quadro.tarefa(tarefa_id).is_some_and(|t| t.tentativas == tentativa) {
            self.agir_na_tarefa(tarefa_id, acao, cx);
        }
    }

    /// O que um botão de tarefa faz. O do cartão manda a primeira ação da coluna; as outras são
    /// dos botões da tarefa aberta. Um pedido por tarefa de cada vez: com um a caminho, ou com a
    /// tarefa já fora da coluna do botão, nada sai.
    ///
    /// Aprovar a entrega só sai da tarefa aberta que está na tela, sem nada por cima: é lá que a
    /// entrega e a nota da revisão estão à vista, e ninguém aprova o que não vê.
    pub(super) fn agir_na_tarefa(&mut self, tarefa_id: &str, acao: Acao, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(tarefa) = sessao.quadro.tarefa(tarefa_id) else { return };
        if sessao.quadro.em_curso(tarefa_id) || !sessao.quadro.acoes(tarefa).contains(&acao) {
            return;
        }
        match acao {
            Acao::AprovarEntrega => {
                if !sessao.entrega_a_vista(tarefa) {
                    return;
                }
                let tentativa = tarefa.tentativas;
                self.pedir_na_tarefa(
                    tarefa_id,
                    move |api, credencial, id| api.aprovar_entrega(credencial, id, tentativa),
                    Self::ao_mudar_tarefa,
                    cx,
                );
            }
            Acao::Editar => self.abrir_formulario_de_tarefa(Some(tarefa_id), cx),
            Acao::Parar => {
                // O servidor já aceitou parar: falta a tarefa sair de Rodando.
                if !sessao.quadro.parando(tarefa_id) {
                    let tentativa = tarefa.tentativas;
                    self.pedir_na_tarefa(
                        tarefa_id,
                        move |api, credencial, id| api.parar_tarefa(credencial, id, tentativa),
                        Self::ao_parar_tarefa,
                        cx,
                    );
                }
            }
            Acao::Arquivar => {
                self.pedir_na_tarefa(tarefa_id, |api, credencial, id| api.arquivar_tarefa(credencial, id), Self::ao_mudar_tarefa, cx);
            }
            Acao::PorNaFila | Acao::TirarDaFila | Acao::MandarDeNovo | Acao::RodarDeNovo | Acao::VoltarAoBacklog => {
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
        let Some((ambiente_id, tentativa)) = sessao.quadro.tarefa(tarefa_id).map(|tarefa| (tarefa.ambiente_id.clone(), tarefa.tentativas))
        else {
            return;
        };
        if !sessao.quadro.comecar(tarefa_id) {
            return;
        }
        sessao.aviso_do_quadro = None;
        let pedido = PedidoDeTarefa {
            tentativa,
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
                    self.recolher_avisos_de_revisao_vencidos(cx);
                    self.conferir_tarefa_aberta(&pedido.credencial, true, cx);
                    self.buscar_historico_da_tarefa_aberta(&pedido.credencial, &pedido.tarefa_id, cx);
                }
            }
            Err(erro) => {
                if matches!(&erro, ErroApi::Servidor { codigo, .. } if codigo == "entrega_desatualizada") {
                    self.carregar_quadro(&pedido.credencial, cx);
                    self.tarefa_aberta_do_fluxo(
                        &pedido.credencial,
                        &awikabot_cliente::contrato::Evento::Ressincronizar,
                        &EfeitoNoQuadro::Nada,
                        cx,
                    );
                }
                self.recusa_no_quadro(&pedido.credencial, Some(&pedido.ambiente_id), &erro, cx);
            }
        }
    }

    /// A resposta de parar. O aceite não traz a tarefa: ela chega pelo fluxo, fora de Rodando.
    fn ao_parar_tarefa(&mut self, pedido: &PedidoDeTarefa, resposta: Result<(), ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        sessao.quadro.terminar(&pedido.tarefa_id);
        match resposta {
            Ok(()) => {
                sessao.quadro.marcar_parando(&pedido.tarefa_id, pedido.tentativa);
                cx.notify();
            }
            // A tarefa terminou sozinha antes de o pedido chegar: não há o que avisar.
            Err(ErroApi::Servidor { codigo, .. }) if codigo == "sem_turno_ativo" => cx.notify(),
            Err(erro) => {
                if matches!(&erro, ErroApi::Servidor { codigo, .. } if codigo == "tentativa_desatualizada") {
                    self.carregar_quadro(&pedido.credencial, cx);
                }
                self.recusa_no_quadro(&pedido.credencial, Some(&pedido.ambiente_id), &erro, cx);
            }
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
        if sessao.kanban_geral_aberto() || (aberto.is_some() && ambiente_id.is_none_or(|ambiente_id| aberto == Some(ambiente_id))) {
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

    // --- Desenho --------------------------------------------------------------------------

    /// A seção "Ambientes" da lateral, entre a lista de bots e o rodapé: uma linha por ambiente,
    /// com o estado curto dele. Até cinco ficam à vista; passando disso, a lista rola.
    pub(super) fn desenhar_ambientes(&self, sessao: &SessaoAberta, compacta: bool, cx: &mut Context<Self>) -> gpui::Div {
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
                    .mx_2()
                    .px_2()
                    .rounded_lg()
                    .py(px(RESPIRO_DA_LINHA))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(escolhido, |linha| linha.bg(tema::selecionado()).text_color(tema::texto_forte()))
                    .when(!escolhido, |linha| linha.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
                    .when(estado.is_none(), |linha| linha.child(crate::desenho::icone(crate::desenho::Icone::Pasta, cor, 15.)))
                    .child(div().flex_1().min_w_0().truncate().child(ambiente.nome.clone()))
                    .children(estado)
                    .tooltip(super::desenho::dica(ambiente.nome.clone()))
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
        let visiveis = if compacta { 2. } else { AMBIENTES_A_VISTA };
        let altura_da_lista = visiveis * (tema::ALTURA_DA_LINHA + 2. * RESPIRO_DA_LINHA);
        secao
            .child(
                div()
                    .id("lista-de-ambientes")
                    .debug_selector(|| "lista-de-ambientes".into())
                    .max_h(px(altura_da_lista))
                    .overflow_y_scroll()
                    .pb_1()
                    .children(linhas),
            )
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
        // As telas de templates e de rotinas vêm antes de tudo isso (D3): o que estava por baixo
        // continua lá.
        let centro = match (&aberto.templates, &aberto.arquivadas, aberto.tarefa_na_tela()) {
            (Some(templates), _, _) => Self::desenhar_templates(sessao, templates, cx).into_any_element(),
            (None, ..) if let Some(rotinas) = &aberto.rotinas => Self::desenhar_rotinas(sessao, rotinas, cx).into_any_element(),
            (None, ..) if let Some(canal) = &aberto.canal => Self::desenhar_canal(sessao, canal, cx).into_any_element(),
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
                    .flex_wrap()
                    .flex_none()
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
                        botao("canal", "# Canal", aberto.canal.is_some())
                            .flex_none()
                            .px_2()
                            .debug_selector(|| "canal".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_canal(cx))),
                    )
                    .child(
                        botao("rotinas", "Rotinas", false)
                            .flex_none()
                            .debug_selector(|| "rotinas".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_rotinas(cx))),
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
    fn desenhar_coluna(
        &self,
        sessao: &SessaoAberta,
        ambiente_id: &str,
        coluna: ColunaDaTarefa,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let valor = valor_da_coluna(coluna);
        let tarefas = sessao.quadro.da_coluna(ambiente_id, coluna);
        let cartoes: Vec<_> =
            tarefas.iter().enumerate().map(|(indice, tarefa)| self.desenhar_cartao(sessao, tarefa, &valor, indice, cx)).collect();
        let (da_coluna, da_lista) = (format!("coluna-{valor}"), format!("cartoes-{valor}"));
        let base = div()
            .debug_selector(move || da_coluna)
            .flex_1()
            .min_w(px(LARGURA_MINIMA_DA_COLUNA))
            .h_full()
            .flex()
            .flex_col()
            .rounded_lg()
            .bg(tema::painel())
            .child(arraste::cabecalho(coluna, tarefas.len()))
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
                    .children(cartoes)
                    .children(delegar::nova_tarefa(sessao, coluna, cx)),
            );
        arraste::coluna(base, sessao, coluna, arraste::Vista::Ambiente, cx)
    }

    /// O botão do cartão: a primeira ação da coluna da tarefa. Com um pedido a caminho sobre ela,
    /// fica apagado e não responde; depois do aceite de parar, diz "Parando…" até ela sair de Rodando.
    /// O cartão em Revisão não tem botão: quem decide a revisão abre a tarefa.
    fn desenhar_acao_do_cartao(
        sessao: &SessaoAberta,
        tarefa: &Tarefa,
        coluna: &str,
        indice: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let acao = sessao.quadro.acao_do_cartao(tarefa)?;
        let parando = acao == Acao::Parar && sessao.quadro.parando(&tarefa.id);
        let espera = parando || sessao.quadro.em_curso(&tarefa.id);
        let (do_botao, tarefa_id) = (format!("acao-{coluna}-{indice}"), tarefa.id.clone());
        let tentativa = tarefa.tentativas;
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
                janela.acionar_botao_da_tarefa(&tarefa_id, tentativa, acao, cx);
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
        let bot = sessao.bots.iter().find(|bot| bot.id == tarefa.bot_id);
        let nome_do_bot = bot.map(super::desenho::nome_com_emblema);
        let cor = bot.map_or_else(tema::texto_secundario, super::desenho::cor_de);
        let fundo = tema::cartao_do_bot(cor);
        let cartao = sessao.quadro.cartao(tarefa, nome_do_bot.as_deref(), &sessao.aprovacoes);
        let (do_cartao, do_selo) = (format!("tarefa-{coluna}-{indice}"), format!("selo-{coluna}-{indice}"));
        let acao = Self::desenhar_acao_do_cartao(sessao, tarefa, coluna, indice, cx);
        let cor_da_prioridade = if cartao.prioridade_alta { tema::estado_de_aviso() } else { tema::texto_secundario() };
        let prioridade = cartao.prioridade.map(|rotulo| texto_pequeno(rotulo, cor_da_prioridade));
        let tentativa = cartao.tentativa.map(|texto| texto_pequeno(texto, tema::texto_secundario()));
        let detalhes = (prioridade.is_some() || tentativa.is_some())
            .then(|| div().flex().items_center().gap_2().children(prioridade).children(tentativa));
        let selo = cartao.selo.map(|selo| texto_pequeno(selo.rotulo().to_owned(), cor_do_selo(&selo)).debug_selector(move || do_selo));
        let tarefa_id = tarefa.id.clone();
        let item = div()
            .id(("tarefa", indice))
            .debug_selector(move || do_cartao)
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_lg()
            .bg(fundo)
            .border_l_2()
            .border_color(cor)
            .cursor_pointer()
            .hover(move |estilo| estilo.bg(fundo.blend(cor.opacity(0.09))))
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
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(cartao.titulo),
            )
            .child(texto_pequeno(cartao.de_quem, tema::legenda(fundo)).w_full().min_w_0().truncate())
            .children(detalhes)
            .children(selo)
            .children(acao);
        let item = delegar::destino(item, sessao, tarefa, cx);
        arraste::cartao(item, sessao, tarefa, arraste::Vista::Ambiente)
    }
}
