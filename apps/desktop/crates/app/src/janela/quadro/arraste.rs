//! Interação comum ao quadro do ambiente e ao Kanban geral. O arraste
//! transporta uma referência ao cartão. A coluna real vem do servidor.

use awikabot_cliente::contrato::{ColunaDaTarefa, Tarefa};
use awikabot_cliente::quadro::{Acao, rotulo_da_coluna, valor_da_coluna};
use gpui::{
    Context, CursorStyle, Div, DragMoveEvent, Empty, EntityId, Pixels, Point, Render, SharedString, Stateful, Window, div, prelude::*, px,
};

use super::{Janela, Lugar, SessaoAberta, Tela, texto_pequeno};
use crate::janela::desenho::dica;
use crate::tema;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::janela) enum Vista {
    Geral,
    Ambiente,
}

struct Cartao {
    sessao: EntityId,
    vista: Vista,
    id: String,
    revisao: u64,
    destinos: Vec<(ColunaDaTarefa, Acao)>,
}

impl Cartao {
    fn novo(s: &SessaoAberta, t: &Tarefa, vista: Vista) -> Option<Self> {
        let destinos = s.quadro.movimentos_do_cartao(t);
        (!destinos.is_empty()).then(|| Self {
            sessao: s.compositor.entity_id(),
            vista,
            id: t.id.clone(),
            revisao: s.quadro.revisao_da_tarefa(&t.id),
            destinos,
        })
    }

    fn acao(&self, coluna: ColunaDaTarefa) -> Option<Acao> {
        self.destinos.iter().find(|(c, _)| *c == coluna).map(|(_, acao)| *acao)
    }

    fn soltar(&self, janela: &mut Janela, coluna: ColunaDaTarefa, cx: &mut Context<Janela>) {
        let Tela::Sessao(s) = &janela.tela else { return };
        let Some(acao) = self.acao(coluna) else { return };
        let Some(tarefa) = s.quadro.tarefa(&self.id) else { return };
        if self.sessao != s.compositor.entity_id()
            || self.revisao != s.quadro.revisao_da_tarefa(&self.id)
            || !s.quadro.movimentos_do_cartao(tarefa).contains(&(coluna, acao))
        {
            return;
        }
        let visivel = match self.vista {
            Vista::Geral => {
                s.kanban_geral_aberto()
                    && (tarefa.canal.is_none()
                        || s.quadro.colunas_do_kanban().iter().any(|(_, grupos)| grupos.iter().any(|g| g.atual.id == self.id)))
            }
            Vista::Ambiente => {
                !s.com_algo_por_cima()
                    && matches!(&s.lugar, Lugar::Quadro(q)
                if q.ambiente_id == tarefa.ambiente_id && q.tarefa.is_none() && q.arquivadas.is_none())
            }
        };
        if visivel {
            janela.agir_na_tarefa(&self.id, acao, cx);
        }
    }
}

struct Previa {
    deslocamento: Point<Pixels>,
    titulo: String,
    dica: String,
}

impl Render for Previa {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl(self.deslocamento.x + px(10.)).pt(self.deslocamento.y + px(10.)).child(
            div()
                .w(px(210.))
                .flex()
                .flex_col()
                .p_3()
                .gap_1()
                .rounded_lg()
                .shadow_lg()
                .bg(tema::elevado())
                .border_1()
                .border_color(tema::destaque())
                .text_color(tema::texto_forte())
                .text_size(px(13.))
                .child(div().truncate().child(self.titulo.clone()))
                .child(texto_pequeno(self.dica.clone(), tema::texto_secundario())),
        )
    }
}

pub(in crate::janela) fn cartao(item: Stateful<Div>, s: &SessaoAberta, t: &Tarefa, vista: Vista) -> Stateful<Div> {
    let Some(cartao) = Cartao::novo(s, t, vista) else {
        return item;
    };
    let titulo = t.titulo.clone();
    item.cursor(CursorStyle::OpenHand).on_drag(cartao, move |cartao, deslocamento, _, cx| {
        let nomes = cartao.destinos.iter().map(|(c, _)| rotulo_da_coluna(*c)).collect::<Vec<_>>();
        cx.new(|_| Previa { deslocamento, titulo: titulo.clone(), dica: format!("Solte em {}", nomes.join(" ou ")) })
    })
}

/// Permite mover sem arrastar, inclusive quando o destino está fora da área visível.
pub(in crate::janela) fn botoes_do_painel(s: &SessaoAberta, t: &Tarefa, cx: &mut Context<Janela>) -> Vec<Stateful<Div>> {
    let Some(cartao) = Cartao::novo(s, t, Vista::Geral) else {
        return Vec::new();
    };
    let cartao = std::rc::Rc::new(cartao);
    cartao
        .destinos
        .iter()
        .copied()
        .enumerate()
        .map(|(n, (coluna, acao))| {
            let cartao = cartao.clone();
            super::botao(("mover-painel", n), acao.rotulo(), false)
                .debug_selector(move || format!("mover-painel-{n}"))
                .on_click(cx.listener(move |j, _, _, cx| cartao.soltar(j, coluna, cx)))
        })
        .collect()
}

pub(in crate::janela) fn cabecalho(coluna: ColunaDaTarefa, total: usize) -> Div {
    use ColunaDaTarefa::*;
    let tinta = match coluna {
        Backlog => tema::texto_secundario(),
        Pronta => tema::destaque(),
        Rodando => tema::cor_de_bot(3),
        Revisao => tema::estado_de_aviso(),
        Falhou => tema::estado_de_erro(),
        Concluida => tema::estado_ok(),
    };
    let fundo = tema::painel().blend(tinta.opacity(0.14));
    div()
        .flex()
        .items_center()
        .flex_none()
        .h(px(34.))
        .pl_2()
        .pr(px(11.))
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(tema::texto_forte())
                .child(rotulo_da_coluna(coluna)),
        )
        .child(
            texto_pequeno(total.to_string(), tema::legenda(fundo))
                .flex_none()
                .px_1()
                .min_w(px(17.))
                .text_center()
                .bg(fundo)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .rounded_md(),
        )
}

struct Redimensionar(ColunaDaTarefa, Vista);

fn largura(valor: Pixels) -> Pixels {
    valor.clamp(px(132.), px(480.))
}

/// A alça ocupa a margem livre do cartão. O duplo clique devolve a coluna ao
/// cálculo automático, sem perder as larguras escolhidas nas outras colunas.
pub(in crate::janela) fn coluna(
    base: Div,
    s: &SessaoAberta,
    coluna: ColunaDaTarefa,
    vista: Vista,
    cx: &mut Context<Janela>,
) -> Stateful<Div> {
    let nome = valor_da_coluna(coluna);
    let seletor = format!("largura-{nome}");
    let alca = div()
        .id("largura")
        .debug_selector(move || seletor)
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(8.))
        .pt_2()
        .flex()
        .justify_center()
        .cursor_col_resize()
        .rounded_md()
        .hover(|e| e.bg(tema::destaque().opacity(0.22)))
        .child(div().w(px(3.)).h(px(15.)).rounded_full().bg(tema::texto_secundario().opacity(0.42)))
        .tooltip(dica("Arraste para ajustar a largura. Clique duas vezes para restaurar."))
        .on_drag(Redimensionar(coluna, vista), |_, _, _, cx| cx.new(|_| Empty))
        .on_click(cx.listener(move |j, ev: &gpui::ClickEvent, _, cx| {
            if ev.click_count() >= 2
                && let Tela::Sessao(s) = &mut j.tela
            {
                s.larguras_do_kanban.remove(&coluna);
                cx.notify();
            }
            cx.stop_propagation();
        }));
    base.relative()
        .id(SharedString::from(format!("destino-{nome}")))
        .when_some(s.larguras_do_kanban.get(&coluna).copied(), |d, l| d.flex_none().w(l).min_w(l).max_w(l))
        .on_drag_move::<Redimensionar>(cx.listener(move |j, ev: &DragMoveEvent<Redimensionar>, _, cx| {
            let ajuste = ev.drag(cx);
            if ajuste.0 != coluna || ajuste.1 != vista {
                return;
            }
            let Tela::Sessao(s) = &mut j.tela else { return };
            let nova = largura(ev.event.position.x - ev.bounds.left() + px(4.));
            if s.larguras_do_kanban.insert(coluna, nova) != Some(nova) {
                cx.notify();
            }
        }))
        .can_drop(move |item, _, _| item.downcast_ref::<Cartao>().is_some_and(|c| c.vista == vista && c.acao(coluna).is_some()))
        .drag_over::<Cartao>(|estilo, _, _, _| {
            estilo.bg(tema::superficie_do_bot(tema::destaque())).border_2().border_color(tema::destaque())
        })
        .on_drop(cx.listener(move |j, item: &Cartao, _, cx| item.soltar(j, coluna, cx)))
        .child(alca)
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn ajustar_a_largura_preserva_espaco_para_as_acoes() {
        assert_eq!(largura(px(-25.)), px(132.));
        assert_eq!(largura(px(201.)), px(201.));
        assert_eq!(largura(px(5000.)), px(480.));
    }
}
