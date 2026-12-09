//! A lista "Precisa de você" na janela: a entrada na lateral, com a contagem, e a tela da lista,
//! por cima da conversa ou do quadro, como a tela "Motores".
//!
//! O que a lista diz e aonde cada linha leva vem de `awikabot_cliente::pendencias`, sem GPUI: ela
//! sai do que a sessão já guarda, a cada desenho, e não tem estado próprio. Aqui ficam o desenho e
//! o caminho comum do clique, que o aviso do sistema também usa (`ir_ao_destino`).
//!
//! A lista não decide nada: aprovar, negar, "Aprovar entrega" e "Retomar" continuam no cartão, na
//! tarefa aberta e no quadro.

use awikabot_cliente::pendencias::{Destino, Linha, TipoDePendencia, lista};
use awikabot_cliente::recarga::Carga;
use gpui::{Context, ScrollHandle, SharedString, div, prelude::*, px};

use super::desenho::dica;
use super::{Janela, SessaoAberta, Tela, botao, texto_pequeno};
use crate::tema;

/// A tela da lista, quando aberta.
pub(super) struct TelaDePendencias {
    rolagem: ScrollHandle,
}

/// O texto da entrada na lateral e o título da tela.
const PRECISA_DE_VOCE: &str = "Precisa de você";

impl SessaoAberta {
    /// Tudo o que espera a pessoa agora, na ordem da tela.
    pub(super) fn pendencias(&self) -> Vec<Linha> {
        lista(&self.aprovacoes, &self.quadro, &self.bots)
    }

    /// A lista pode não estar inteira: a busca dos pedidos ou a do quadro falhou, e tenta de novo.
    fn pendencias_incompletas(&self) -> bool {
        self.carga_de_aprovacoes == Carga::Falhou || self.carga_do_quadro == Carga::Falhou
    }
}

fn cor_do_tipo(tipo: TipoDePendencia) -> gpui::Rgba {
    match tipo {
        TipoDePendencia::Falhou => tema::estado_de_erro(),
        TipoDePendencia::Aprovacao | TipoDePendencia::EsteiraParada | TipoDePendencia::Revisao => tema::estado_de_aviso(),
    }
}

impl Janela {
    /// O clique em "Precisa de você": a lista toma o lugar da conversa ou do quadro, que ficam como
    /// estavam por baixo, e fecha o formulário de bot, a tela "Motores" e o formulário do quadro.
    pub(super) fn abrir_pendencias(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.pendencias.is_some() {
            return;
        }
        self.fechar_formulario(cx);
        self.fechar_motores(cx);
        self.fechar_formulario_do_quadro(cx);
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        sessao.pendencias = Some(TelaDePendencias { rolagem: ScrollHandle::new() });
        // A lista não tem campo: o teclado fica na janela, e o Esc a fecha.
        self.foco_pendente = Some(self.foco.clone());
        cx.notify();
    }

    pub(super) fn fechar_pendencias(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.pendencias.take().is_some() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    /// Leva a pessoa aonde uma pendência mora: o caminho do clique numa linha da lista e no aviso
    /// do sistema. Fecha antes o que está por cima, a lista, a tela "Motores", o formulário do quadro
    /// e as telas de templates e de rotinas: com eles, o cartão não estaria à vista.
    pub(super) fn ir_ao_destino(&mut self, destino: Destino, cx: &mut Context<Self>) {
        self.fechar_pendencias(cx);
        self.fechar_motores(cx);
        self.fechar_formulario_do_quadro(cx);
        self.fechar_templates(cx);
        self.fechar_rotinas(cx);
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        match destino {
            Destino::Conversa { bot_id } => self.ir_a_conversa_do_bot(&credencial, bot_id, cx),
            Destino::Tarefa { tarefa_id, bot_id, aprovacao_id } => {
                self.ir_a_tarefa(&credencial, &tarefa_id, aprovacao_id.as_deref(), &bot_id, cx);
            }
            Destino::Quadro { ambiente_id } => self.abrir_quadro(&credencial, ambiente_id, cx),
            Destino::Nenhum => {}
        }
    }

    // --- Desenho --------------------------------------------------------------------------

    /// A entrada "Precisa de você" na lateral, entre a lista de bots e a seção "Ambientes". Na barra
    /// recolhida, só a contagem, com o nome na dica. O nome de teste é o mesmo nas duas.
    pub(super) fn desenhar_entrada_de_pendencias(
        &self,
        sessao: &SessaoAberta,
        recolhida: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let quantas = sessao.pendencias().len();
        let aberta = sessao.pendencias.is_some();
        let cor = if quantas > 0 { tema::estado_de_aviso() } else { tema::texto_secundario() };
        let contagem = div()
            .flex_none()
            .text_size(px(tema::TAMANHO_PEQUENO))
            .text_color(cor)
            .when(quantas > 0, |contagem| contagem.font_weight(gpui::FontWeight::SEMIBOLD))
            .debug_selector(|| "contagem-de-pendencias".into())
            .child(quantas.to_string());
        let entrada = div()
            .id("precisa-de-voce")
            .debug_selector(|| "precisa-de-voce".into())
            .flex_none()
            .flex()
            .items_center()
            .cursor_pointer()
            .when(aberta, |entrada| entrada.bg(tema::selecionado()).text_color(tema::texto_forte()))
            .when(!aberta, |entrada| entrada.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_pendencias(cx)));
        if recolhida {
            let nome: SharedString = format!("{PRECISA_DE_VOCE}: {quantas}").into();
            return entrada.size(px(40.)).justify_center().rounded_md().child(contagem).tooltip(dica(nome));
        }
        entrada
            .px_3()
            .py_1p5()
            .gap_2()
            .border_t_1()
            .border_color(tema::divisoria())
            .child(div().flex_1().min_w_0().truncate().child(PRECISA_DE_VOCE))
            .child(contagem)
    }

    /// Uma linha da lista: o tipo, a primeira linha e o detalhe. O clique leva aonde ela mora.
    fn desenhar_pendencia(linha: Linha, indice: usize, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let destino = linha.destino.clone();
        let leva = destino != Destino::Nenhum;
        div()
            .id(("pendencia", indice))
            .debug_selector(move || format!("pendencia-{indice}"))
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::divisoria())
            .when(leva, |linha| linha.cursor_pointer().hover(|estilo| estilo.border_color(tema::borda_de_controle())))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_color(tema::texto_forte()).child(linha.titulo))
                    .child(texto_pequeno(linha.tipo.rotulo(), cor_do_tipo(linha.tipo)).flex_none()),
            )
            .child(texto_pequeno(linha.detalhe, tema::texto_secundario()).w_full().min_w_0().truncate())
            .on_click(cx.listener(move |janela, _, _, cx| janela.ir_ao_destino(destino.clone(), cx)))
    }

    /// A tela da lista, no lugar da conversa ou do quadro.
    pub(super) fn desenhar_pendencias(&self, sessao: &SessaoAberta, tela: &TelaDePendencias, cx: &mut Context<Self>) -> gpui::Div {
        let linhas: Vec<_> =
            sessao.pendencias().into_iter().enumerate().map(|(indice, linha)| Self::desenhar_pendencia(linha, indice, cx)).collect();
        let vazia = linhas.is_empty().then(|| {
            div().text_color(tema::texto_secundario()).debug_selector(|| "pendencias-vazia".into()).child("Nada espera por você.")
        });
        // Com uma busca falhando, a lista pode estar sem algum item: a pessoa sabe, e a busca segue sozinha.
        let incompleta = sessao.pendencias_incompletas().then(|| {
            div()
                .text_color(tema::estado_de_aviso())
                .debug_selector(|| "pendencias-incompleta".into())
                .child("Não foi possível buscar tudo do servidor: a lista pode estar incompleta. O app tenta de novo sozinho.")
        });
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
                    .child(div().flex_1().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(PRECISA_DE_VOCE))
                    .child(
                        botao("fechar-pendencias", "Fechar", false)
                            .debug_selector(|| "fechar-pendencias".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_pendencias(cx))),
                    ),
            )
            .child(
                div().id("lista-de-pendencias").track_scroll(&tela.rolagem).flex_1().min_h_0().overflow_y_scroll().p_4().child(
                    div()
                        .w_full()
                        .max_w(px(640.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().text_color(tema::texto_secundario()).child(
                            "O que só anda quando você age, em todos os bots e ambientes. Clique numa linha para ir aonde ela está: a decisão é tomada lá.",
                        ))
                        .children(incompleta)
                        .children(vazia)
                        .children(linhas),
                ),
            )
    }
}
