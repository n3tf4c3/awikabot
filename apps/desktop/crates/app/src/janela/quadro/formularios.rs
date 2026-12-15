//! Os formulários de ambiente e de tarefa do quadro.

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::catalogo::rotulo_do_bot;
use awikabot_cliente::contrato::{Ambiente, AmbienteEdicao, Tarefa, limites};
use awikabot_cliente::formulario_tarefa::{
    CamposTarefa, ErrosTarefa, PRIORIDADES, campos_da_tarefa, edicao_da_tarefa, validar_ambiente, validar_tarefa,
};
use awikabot_cliente::quadro::{Suporte, mensagem_da_recusa};
use gpui::{App, Context, ElementId, Entity, Focusable, SharedString, Subscription, div, prelude::*, px};

use super::super::{Janela, SessaoAberta, Tela, botao, campo_do_formulario, rotulo_do_campo, texto_pequeno};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

/// O formulário de ambiente ou o de tarefa, na área central, no lugar da conversa ou das colunas.
/// O formulário de bot e a tela "Motores" abrem por cima dele, e fechá-los volta a ele.
pub(in crate::janela) struct FormularioDoQuadro {
    /// Qual abertura é esta: a resposta do pedido de um formulário que já fechou não mexe neste.
    pub(super) abertura: u64,
    pub(super) qual: Qual,
}

pub(super) enum Qual {
    Ambiente(FormularioDeAmbiente),
    /// Bem maior que o de ambiente: fica fora do enum.
    Tarefa(Box<FormularioDeTarefa>),
}

/// O pedido do formulário de ambiente que saiu e ainda não voltou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PedidoDoAmbiente {
    Salvar,
    Apagar,
}

pub(super) struct FormularioDeAmbiente {
    /// O ambiente em edição; `None` quando é um ambiente novo.
    pub(super) ambiente: Option<Ambiente>,
    pub(super) nome: Entity<CampoDeTexto>,
    /// A pessoa já tentou salvar: daí em diante o aviso do campo acompanha o que está nele.
    pub(super) tentou: bool,
    pub(super) pedido: Option<PedidoDoAmbiente>,
    /// Enter no nome salva.
    _confirmado: Subscription,
}

pub(super) struct FormularioDeTarefa {
    pub(super) ambiente_id: String,
    /// A tarefa em edição, como estava quando o formulário abriu; `None` quando é uma tarefa nova.
    pub(super) tarefa: Option<Tarefa>,
    pub(super) titulo: Entity<CampoDeTexto>,
    pub(super) descricao: Entity<CampoDeTexto>,
    /// Escolhido na lista; vazio enquanto não há bot nenhum, e assim o formulário não salva.
    pub(super) bot_id: String,
    /// Escolhido na lista; `None` é o "Sem template".
    pub(super) template_id: Option<String>,
    pub(super) prioridade: i64,
    /// A pessoa já tentou salvar: daí em diante o aviso de cada campo acompanha o que está nele.
    pub(super) tentou: bool,
    pub(super) ocupado: bool,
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
    pub(super) fn erros(&self, cx: &App) -> ErrosTarefa {
        if !self.tentou {
            return ErrosTarefa::default();
        }
        validar_tarefa(&self.campos(cx)).err().unwrap_or_default()
    }
}

impl FormularioDeAmbiente {
    /// O aviso do nome, pela mesma regra do formulário de tarefa.
    pub(super) fn erro(&self, cx: &App) -> Option<String> {
        if !self.tentou {
            return None;
        }
        validar_ambiente(self.nome.read(cx).texto()).err()
    }
}

impl FormularioDoQuadro {
    /// Os campos de texto, na ordem em que o Tab passa por eles.
    pub(in crate::janela) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        match &self.qual {
            Qual::Ambiente(formulario) => vec![&formulario.nome],
            Qual::Tarefa(formulario) => vec![&formulario.titulo, &formulario.descricao],
        }
    }

    /// O ambiente de que o formulário depende: o que ele renomeia, ou o da tarefa. Sem esse
    /// ambiente, o formulário não tem o que salvar.
    pub(super) fn ambiente_id(&self) -> Option<&str> {
        match &self.qual {
            Qual::Ambiente(formulario) => formulario.ambiente.as_ref().map(|ambiente| ambiente.id.as_str()),
            Qual::Tarefa(formulario) => Some(&formulario.ambiente_id),
        }
    }

    /// O pedido de apagar este ambiente saiu deste formulário e ainda não voltou.
    pub(super) fn apagando(&self, ambiente_id: &str) -> bool {
        matches!(&self.qual, Qual::Ambiente(formulario) if formulario.pedido == Some(PedidoDoAmbiente::Apagar))
            && self.ambiente_id() == Some(ambiente_id)
    }
}

impl Janela {
    // --- Os formulários do quadro ---------------------------------------------------------

    /// Põe um formulário do quadro na área central, com o teclado no primeiro campo. O formulário
    /// de bot e a tela "Motores" saem da frente dele.
    fn por_formulario_do_quadro(&mut self, qual: Qual, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        sessao.formulario = None;
        sessao.motores = None;
        sessao.google = None;
        sessao.pendencias = None;
        // Ele ficaria por baixo da tela de templates ou de rotinas, que estão por cima de tudo: quem o
        // abriu quer vê-lo.
        sessao.sair_das_telas_do_cabecalho();
        sessao.aberturas_do_quadro += 1;
        let formulario = FormularioDoQuadro { abertura: sessao.aberturas_do_quadro, qual };
        self.foco_pendente = formulario.campos().first().map(|campo| campo.focus_handle(cx));
        sessao.formulario_do_quadro = Some(formulario);
        sessao.aviso_do_quadro = None;
        cx.notify();
    }

    /// Fecha o formulário do quadro, sem salvar. O pedido que ele já mandou segue, e a resposta
    /// vale para o quadro.
    pub(in crate::janela) fn fechar_formulario_do_quadro(&mut self, cx: &mut Context<Self>) {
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
    pub(in crate::janela) fn conferir_formulario_do_quadro(&mut self, cx: &mut Context<Self>) {
        self.conferir_formulario_de_template(cx);
        self.conferir_formulario_de_rotina(cx);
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
    pub(super) fn abrir_formulario_de_ambiente(&mut self, ambiente_id: Option<&str>, cx: &mut Context<Self>) {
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
    pub(super) fn renomear_ambiente_aberto(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn apagar_ambiente(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn abrir_formulario_de_tarefa(&mut self, tarefa_id: Option<&str>, cx: &mut Context<Self>) {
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

    pub(super) fn escolher_bot_da_tarefa(&mut self, bot_id: &str, cx: &mut Context<Self>) {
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

    // --- Desenho dos formulários ------------------------------------------------------------

    /// O formulário do quadro, na área central: o título, o corpo, que rola, e os botões.
    pub(in crate::janela) fn desenhar_formulario_do_quadro(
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

fn aviso_do_campo(erro: String) -> gpui::Div {
    texto_pequeno(erro, tema::estado_de_erro())
}

/// Um campo de texto de um formulário do quadro, como o do formulário de bot, com o aviso dele
/// embaixo. O aviso tem nome de teste: é por ele que o teste vê a tela acompanhar o campo.
pub(super) fn campo_com_aviso(
    rotulo: &'static str,
    campo: &Entity<CampoDeTexto>,
    explicacao: Option<&'static str>,
    erro: Option<String>,
    seletor: &'static str,
) -> gpui::Div {
    campo_do_formulario(rotulo, campo, explicacao, None)
        .children(erro.map(|erro| aviso_do_campo(erro).debug_selector(move || seletor.into())))
}

/// Um item de uma lista de escolha única de um formulário do quadro: o marcado tem a cor de
/// destaque. O item não passa da largura do formulário, e o texto que não cabe é cortado.
pub(super) fn opcao_da_lista(
    id: impl Into<ElementId>,
    seletor: String,
    rotulo: impl Into<SharedString>,
    marcado: bool,
) -> gpui::Stateful<gpui::Div> {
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
