//! A sugestão usa só o rascunho atual. A consulta de responsáveis não leva a conversa.

use awikabot_cliente::contrato::limites;
use awikabot_cliente::profissao::{DestinoSugerido, sugerir_destino};
use gpui::{App, Context, div, prelude::*, px};

use super::{Janela, Lugar, SessaoAberta, Tela, botao, respondendo, texto_pequeno};
use crate::tema;

impl SessaoAberta {
    pub(super) fn destino_sugerido(&self, cx: &App) -> Option<DestinoSugerido> {
        let id = self.selecionado.as_ref()?;
        let bot = self.bots.iter().find(|bot| &bot.id == id)?;
        let perfil = bot.especialidade.as_ref()?;
        if !matches!(self.lugar, Lugar::Conversa) || respondendo(bot, &self.conversa) || self.rascunhos.enviando(id) {
            return None;
        }
        sugerir_destino(&perfil.funcao, self.compositor.read(cx).texto())
    }
}

impl Janela {
    /// Um clique atrasado em "Delegar" nunca deve virar envio direto.
    pub(super) fn mostrar_equipes(&mut self, destino: DestinoSugerido, cx: &mut Context<Self>) {
        if let Tela::Sessao(sessao) = &mut self.tela
            && sessao.destino_sugerido(cx) == Some(destino)
        {
            sessao.escolhendo_equipe = true;
            cx.notify();
        }
    }

    pub(super) fn escolha_da_equipe(sessao: &SessaoAberta, destino: DestinoSugerido, cx: &mut Context<Self>) -> gpui::Div {
        let ambientes = sessao.quadro.ambientes();
        let cabe = sessao.compositor.read(cx).texto().trim().encode_utf16().count() <= limites::PEDIDO_DO_CANAL;
        let dica = if !cabe {
            format!("Para delegar, reduza o pedido a {} caracteres. O rascunho está intacto.", limites::PEDIDO_DO_CANAL)
        } else if ambientes.is_empty() {
            "Crie um ambiente e configure a equipe do canal para delegar.".into()
        } else {
            format!("Escolha um ambiente para procurar um {}. Confira a equipe antes de enviar.", destino.titulo)
        };
        let opcoes = ambientes.iter().enumerate().map(|(i, ambiente)| {
            let id = ambiente.id.clone();
            botao(("delegar-ambiente", i), ambiente.nome.clone(), false)
                .max_w_full()
                .truncate()
                .debug_selector(move || format!("delegar-ambiente-{i}"))
                .on_click(cx.listener(move |janela, _, _, cx| janela.preparar_delegacao(&id, destino, cx)))
        });
        div()
            .flex_none()
            .mx_4()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .bg(tema::painel())
            .child(texto_pequeno(dica, tema::texto_forte()).whitespace_normal())
            .when(cabe && !ambientes.is_empty(), |painel| {
                painel.child(
                    div()
                        .id("destinos-conversa")
                        .max_h(px(110.))
                        .overflow_y_scroll()
                        .child(div().flex().flex_wrap().gap_2().children(opcoes)),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(botao("enviar-aqui", "Enviar a este bot", false).debug_selector(|| "enviar-aqui".into()).on_click(cx.listener(
                        move |j, _, _, cx| {
                            if let Tela::Sessao(s) = &j.tela
                                && s.escolhendo_equipe
                                && s.destino_sugerido(cx) == Some(destino)
                            {
                                j.enviar_aqui(cx);
                            }
                        },
                    )))
                    .child(texto_pequeno("Esc para voltar", tema::texto_secundario())),
            )
    }

    fn preparar_delegacao(&mut self, ambiente: &str, destino: DestinoSugerido, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if !sessao.escolhendo_equipe || sessao.destino_sugerido(cx) != Some(destino) || sessao.quadro.ambiente(ambiente).is_none() {
            return;
        }
        let texto = sessao.compositor.read(cx).texto().trim().to_owned();
        if texto.encode_utf16().count() > limites::PEDIDO_DO_CANAL {
            return;
        }
        sessao.escolhendo_equipe = false;
        let credencial = sessao.credencial.clone();
        self.abrir_quadro(&credencial, ambiente.to_owned(), cx);
        self.abrir_canal_da_conversa(texto, destino.funcao, cx);
    }
}
