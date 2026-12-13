//! A tela de templates do quadro e o formulário de criar, editar e apagar um template.

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::catalogo::rotulo_do_bot;
use awikabot_cliente::contrato::{RevisaoDeTemplate, Template, limites};
use awikabot_cliente::formulario_tarefa::{
    CamposTemplate, ErrosTemplate, REVISOES, ajuda_da_revisao, bots_revisores, campos_do_template, revisao_do_valor,
    revisao_na_lista_com_bots, rotulo_da_revisao, validar_template, validar_template_em_edicao, valor_da_revisao,
};
use awikabot_cliente::quadro::mensagem_da_recusa;
use gpui::{App, Context, Entity, Focusable, SharedString, Subscription, div, prelude::*, px};

use super::super::{Janela, SessaoAberta, Tela, botao, rotulo_do_campo, texto_pequeno};
use super::Lugar;
use super::formularios::{campo_com_aviso, opcao_da_lista};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

/// A tela de templates: a lista deles e, no lugar dela, o formulário de um. Fica por cima de tudo o
/// que o quadro mostra, tarefa aberta e lista de arquivadas inclusive.
pub(in crate::janela) struct TelaDeTemplates {
    pub(super) formulario: Option<FormularioDeTemplate>,
}

impl TelaDeTemplates {
    /// Os campos de texto, na ordem em que o Tab passa por eles: os do formulário, se há um aberto.
    pub(in crate::janela) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        self.formulario.iter().flat_map(|formulario| [&formulario.nome, &formulario.instrucoes]).collect()
    }
}

/// O pedido do formulário de template que saiu e ainda não voltou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PedidoDoTemplate {
    Salvar,
    Apagar,
}

pub(super) struct FormularioDeTemplate {
    /// Qual abertura é esta, tirada de `aberturas_de_tarefa`: a resposta do pedido de um formulário
    /// que já fechou não mexe neste, e a de uma tela que a pessoa deixou não a reabre.
    pub(super) abertura: u64,
    /// O template em edição, como estava quando o formulário abriu; `None` quando é um template novo.
    pub(super) template: Option<Template>,
    pub(super) nome: Entity<CampoDeTexto>,
    pub(super) instrucoes: Entity<CampoDeTexto>,
    /// A revisão escolhida, no valor do contrato. Num template de um servidor mais novo, pode ser
    /// uma que a lista não tem: fica como veio até a pessoa escolher outra.
    pub(super) revisao: String,
    /// O bot escolhido para revisar quando `revisao` é `bot`.
    pub(super) revisor_bot_id: Option<String>,
    /// O template opcional que o bot revisor segue quando `revisao` é `bot`.
    pub(super) revisor_template_id: Option<String>,
    /// A pessoa já tentou salvar: daí em diante o aviso de cada campo acompanha o que está nele.
    pub(super) tentou: bool,
    pub(super) pedido: Option<PedidoDoTemplate>,
    /// Enter no nome salva.
    _confirmado: Subscription,
}

impl FormularioDeTemplate {
    pub(super) fn campos(&self, cx: &App) -> CamposTemplate {
        CamposTemplate {
            nome: self.nome.read(cx).texto().to_owned(),
            instrucoes: self.instrucoes.read(cx).texto().to_owned(),
            revisao: self.revisao.clone(),
            revisor_bot_id: self.revisor_bot_id.clone(),
            revisor_template_id: self.revisor_template_id.clone(),
        }
    }

    /// O aviso de cada campo, pela mesma regra do formulário de tarefa: nenhum antes da primeira
    /// tentativa de salvar, e depois dela, o do que está no campo agora.
    pub(super) fn erros(&self, cx: &App) -> ErrosTemplate {
        if !self.tentou {
            return ErrosTemplate::default();
        }
        let campos = self.campos(cx);
        match &self.template {
            Some(original) => validar_template_em_edicao(original, &campos).err().unwrap_or_default(),
            None => validar_template(&campos).err().unwrap_or_default(),
        }
    }
}

/// O que o pedido do formulário de template leva de volta: de qual formulário saiu, para a resposta
/// não mexer em outro, e a revisão do template lida antes de ele sair.
pub(super) struct PedidoDeTemplate {
    pub(super) credencial: Credencial,
    pub(super) abertura: u64,
    pub(super) revisao: u64,
}

pub(super) const AVISO_DE_TEMPLATE_APAGADO: &str = "O template foi apagado em outro aparelho.";

impl Janela {
    // --- A tela de templates --------------------------------------------------------------

    /// "Templates", no cabeçalho do quadro: a lista deles toma o lugar do que o quadro mostra, por
    /// cima também da tarefa aberta e das arquivadas, que continuam por baixo.
    pub(super) fn abrir_templates(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        // A tela de rotinas mora no mesmo lugar: sai da frente.
        sessao.sair_da_tela_de_rotinas();
        sessao.sair_da_tela_do_canal();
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
    pub(in crate::janela) fn fechar_templates(&mut self, cx: &mut Context<Self>) {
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
    pub(in crate::janela) fn fechar_camada_de_templates(&mut self, cx: &mut Context<Self>) -> bool {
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
        templates.formulario = Some(FormularioDeTemplate {
            abertura,
            template,
            nome,
            instrucoes,
            revisao: campos.revisao,
            revisor_bot_id: campos.revisor_bot_id,
            revisor_template_id: campos.revisor_template_id,
            tentou: false,
            pedido: None,
            _confirmado: confirmado,
        });
        cx.notify();
    }

    /// O clique num item da lista de revisão do formulário de template.
    fn escolher_revisao_do_template(&mut self, revisao: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let primeiro_revisor = bots_revisores(&sessao.bots, sessao.catalogo.as_ref()).first().map(|bot| bot.id.clone());
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.templates.as_mut().and_then(|templates| templates.formulario.as_mut()) else { return };
        formulario.revisao = revisao.to_owned();
        if revisao_do_valor(revisao) == Some(RevisaoDeTemplate::Bot) {
            if formulario.revisor_bot_id.is_none() {
                formulario.revisor_bot_id = primeiro_revisor;
            }
        } else {
            formulario.revisor_bot_id = None;
            formulario.revisor_template_id = None;
        }
        cx.notify();
    }

    /// O clique num bot na lista "Bot revisor" do formulário de template.
    fn escolher_revisor_bot(&mut self, bot_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.templates.as_mut().and_then(|templates| templates.formulario.as_mut()) else { return };
        formulario.revisor_bot_id = Some(bot_id.to_owned());
        cx.notify();
    }

    /// O clique num item da lista "Template do revisor" do formulário de template.
    fn escolher_revisor_template(&mut self, template_id: Option<&str>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.templates.as_mut().and_then(|templates| templates.formulario.as_mut()) else { return };
        formulario.revisor_template_id = template_id.map(str::to_owned);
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
    pub(super) fn conferir_formulario_de_template(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn salvar_template(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.templates.as_mut().and_then(|templates| templates.formulario.as_mut()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.tentou = true;
        sessao.aviso_do_quadro = None;
        let campos = formulario.campos(cx);
        let abertura = formulario.abertura;
        match &formulario.template {
            None => {
                let entrada = match validar_template(&campos) {
                    Ok(entrada) => entrada,
                    Err(erros) => {
                        if erros.nome.is_some() {
                            self.foco_pendente = Some(formulario.nome.focus_handle(cx));
                        } else if erros.instrucoes.is_some() {
                            self.foco_pendente = Some(formulario.instrucoes.focus_handle(cx));
                        }
                        cx.notify();
                        return;
                    }
                };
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
            Some(template) => match validar_template_em_edicao(template, &campos) {
                Err(erros) => {
                    if erros.nome.is_some() {
                        self.foco_pendente = Some(formulario.nome.focus_handle(cx));
                    } else if erros.instrucoes.is_some() {
                        self.foco_pendente = Some(formulario.instrucoes.focus_handle(cx));
                    }
                    cx.notify();
                    return;
                }
                // Nada mudou: salvar é só fechar.
                Ok(None) => self.fechar_formulario_de_template(None, cx),
                Ok(Some(edicao)) => {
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
    pub(super) fn ao_salvar_template(&mut self, pedido: &PedidoDeTemplate, resposta: Result<Template, ErroApi>, cx: &mut Context<Self>) {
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
    pub(super) fn apagar_template(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn depois_de_apagar_template(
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
    pub(super) fn desenhar_templates(sessao: &SessaoAberta, templates: &TelaDeTemplates, cx: &mut Context<Self>) -> gpui::Div {
        if let Some(formulario) = &templates.formulario {
            return Self::desenhar_formulario_de_template(sessao, formulario, cx);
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
                // Só o template que pede revisão diz isso na linha dele.
                let revisao = revisao_na_lista_com_bots(template, &sessao.bots).map(|revisao| {
                    texto_pequeno(revisao, tema::texto_secundario())
                        .flex_none()
                        .max_w(px(180.))
                        .truncate()
                        .debug_selector(move || format!("revisao-do-template-{indice}"))
                });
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
                    .children(revisao)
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
    fn desenhar_formulario_de_template(sessao: &SessaoAberta, formulario: &FormularioDeTemplate, cx: &mut Context<Self>) -> gpui::Div {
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
        // A revisão: as escolhas do contrato e, na frente delas, a que este app não conhece, se o
        // template veio com uma. Ela aparece marcada e como veio, e o clique nela não muda nada:
        // só sai de lá se a pessoa escolher uma das outras.
        let desconhecida = revisao_do_valor(&formulario.revisao).is_none().then(|| {
            opcao_da_lista(
                "template-revisao-desconhecida",
                "template-revisao-desconhecida".to_owned(),
                rotulo_da_revisao(&formulario.revisao).to_owned(),
                true,
            )
            .cursor_default()
        });
        let lista_de_revisoes = div().flex().flex_wrap().gap_2().children(desconhecida).children(REVISOES.iter().enumerate().map(
            |(indice, (revisao, rotulo))| {
                let valor = valor_da_revisao(*revisao);
                opcao_da_lista(("template-revisao", indice), format!("template-revisao-{indice}"), *rotulo, valor == formulario.revisao)
                    .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_revisao_do_template(&valor, cx)))
            },
        ));
        let revisao = div().flex().flex_col().gap_1().child(rotulo_do_campo("Revisão")).child(lista_de_revisoes).child(
            texto_pequeno(ajuda_da_revisao(&formulario.revisao), tema::texto_apagado())
                .whitespace_normal()
                .debug_selector(|| "ajuda-da-revisao".into()),
        );
        // Os campos do bot revisor só aparecem quando a revisão escolhida é "Pelo bot".
        let do_revisor_bot = (revisao_do_valor(&formulario.revisao) == Some(RevisaoDeTemplate::Bot)).then(|| {
            let elegiveis = bots_revisores(&sessao.bots, sessao.catalogo.as_ref());
            let lista_de_bots = if elegiveis.is_empty() {
                div().child(
                    texto_pequeno("Nenhum bot com motor que faz revisão (Claude Code ou Codex).", tema::texto_apagado())
                        .whitespace_normal()
                        .debug_selector(|| "sem-bot-revisor".into()),
                )
            } else {
                div().flex().flex_wrap().gap_2().children(elegiveis.iter().enumerate().map(|(indice, bot)| {
                    let bot_id = bot.id.clone();
                    let marcado = formulario.revisor_bot_id.as_deref() == Some(bot.id.as_str());
                    opcao_da_lista(
                        ("template-revisor-bot", indice),
                        format!("template-revisor-bot-{indice}"),
                        rotulo_do_bot(sessao.catalogo.as_ref(), bot),
                        marcado,
                    )
                    .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_revisor_bot(&bot_id, cx)))
                }))
            };
            let aviso_do_bot = erros
                .revisor_bot
                .map(|aviso| texto_pequeno(aviso, tema::estado_de_aviso()).debug_selector(|| "aviso-do-revisor-bot".into()));
            let proprio_id = formulario.template.as_ref().map(|template| template.id.as_str());
            let outros_templates: Vec<_> =
                sessao.quadro.templates().iter().filter(|template| Some(template.id.as_str()) != proprio_id).collect();
            let lista_de_templates = div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    opcao_da_lista(
                        "template-revisor-template-nenhum",
                        "template-revisor-template-nenhum".to_owned(),
                        "Sem template".to_owned(),
                        formulario.revisor_template_id.is_none(),
                    )
                    .on_click(cx.listener(|janela, _, _, cx| janela.escolher_revisor_template(None, cx))),
                )
                .children(outros_templates.iter().enumerate().map(|(indice, template)| {
                    let template_id = template.id.clone();
                    let marcado = formulario.revisor_template_id.as_deref() == Some(template.id.as_str());
                    opcao_da_lista(
                        ("template-revisor-template", indice),
                        format!("template-revisor-template-{indice}"),
                        template.nome.clone(),
                        marcado,
                    )
                    .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_revisor_template(Some(&template_id), cx)))
                }));
            let aviso_do_template = erros
                .revisor_template
                .map(|aviso| texto_pequeno(aviso, tema::estado_de_aviso()).debug_selector(|| "aviso-do-revisor-template".into()));
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Bot revisor")).child(lista_de_bots).children(aviso_do_bot))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(rotulo_do_campo("Template do revisor"))
                        .child(lista_de_templates)
                        .child(
                            texto_pequeno("Opcional: as instruções deste template vão junto com as do bot revisor.", tema::texto_apagado())
                                .whitespace_normal(),
                        )
                        .children(aviso_do_template),
                )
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
            .child(revisao)
            .children(do_revisor_bot)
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
