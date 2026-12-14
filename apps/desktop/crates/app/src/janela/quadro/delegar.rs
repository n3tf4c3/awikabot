//! O bot da lateral é uma origem de arraste. Soltar sobre um cartão muda
//! apenas o responsável. Soltar no espaço livre prepara uma nova tarefa.

use std::cell::OnceCell;
use std::collections::HashMap;

use awikabot_cliente::contrato::{Bot, ColunaDaTarefa, Tarefa, TarefaEdicao};
use gpui::{Context, CursorStyle, Div, EntityId, Pixels, Point, Render, Rgba, Stateful, Window, div, prelude::*, px};

use super::{Janela, Lugar, SessaoAberta, Tela, botao, texto_pequeno};
use crate::desenho::{Olhar, avatar};
use crate::janela::desenho::{cor_de, dica};
use crate::tema;

#[derive(PartialEq)]
enum QuadroVisivel {
    Geral,
    Ambiente(String),
}

fn visivel(s: &SessaoAberta) -> Option<QuadroVisivel> {
    if s.kanban_geral_aberto() {
        return Some(QuadroVisivel::Geral);
    }
    match &s.lugar {
        Lugar::Quadro(q) if !s.com_algo_por_cima() && q.tarefa.is_none() && q.arquivadas.is_none() => {
            Some(QuadroVisivel::Ambiente(q.ambiente_id.clone()))
        }
        _ => None,
    }
}

struct BotEmArraste {
    sessao: EntityId,
    quadro: QuadroVisivel,
    id: String,
    cor: Rgba,
    // Uma edição recebida entre pegar o bot e soltá-lo invalida só o cartão
    // alterado. A foto é montada no começo do gesto, não a cada desenho.
    alvos: OnceCell<HashMap<String, (u64, u64)>>,
}

impl BotEmArraste {
    fn continua_visivel(&self, s: &SessaoAberta) -> bool {
        s.compositor.entity_id() == self.sessao && visivel(s).as_ref() == Some(&self.quadro) && s.bots.iter().any(|b| b.id == self.id)
    }

    fn registrar_alvos(&self, s: &SessaoAberta) {
        self.alvos.get_or_init(|| {
            s.quadro
                .tarefas()
                .iter()
                .filter(|t| s.quadro.aceita_delegacao(t) && t.bot_id != self.id)
                .filter(|t| match &self.quadro {
                    QuadroVisivel::Geral => true,
                    QuadroVisivel::Ambiente(id) => t.ambiente_id == *id,
                })
                .map(|t| (t.id.clone(), (s.quadro.revisao_da_tarefa(&t.id), t.atualizada_em)))
                .collect()
        });
    }

    fn aceita(&self, id: &str, revisao: u64, atualizada_em: u64) -> bool {
        self.alvos.get().and_then(|alvos| alvos.get(id)) == Some(&(revisao, atualizada_em))
    }
}

struct PreviaDoBot {
    deslocamento: Point<Pixels>,
    cor: Rgba,
    nome: String,
}

impl Render for PreviaDoBot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl(self.deslocamento.x + px(12.)).pt(self.deslocamento.y + px(10.)).child(
            div()
                .w(px(222.))
                .p_2()
                .flex()
                .gap_2()
                .items_center()
                .rounded_lg()
                .shadow_lg()
                .border_1()
                .border_color(self.cor)
                .bg(tema::elevado())
                .child(avatar(self.cor, 38., Olhar::Frente))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(tema::texto_forte())
                                .child(self.nome.clone()),
                        )
                        .child(texto_pequeno("Solte no Backlog", tema::texto_secundario())),
                ),
        )
    }
}

pub(in crate::janela) fn origem(linha: Stateful<Div>, s: &SessaoAberta, bot: &Bot, cx: &Context<Janela>) -> Stateful<Div> {
    let Some(quadro) = visivel(s) else { return linha };
    let janela = cx.weak_entity();
    let nome = bot.nome.clone();
    let dados = BotEmArraste { sessao: s.compositor.entity_id(), quadro, id: bot.id.clone(), cor: cor_de(bot), alvos: OnceCell::new() };
    linha.cursor(CursorStyle::OpenHand).on_drag(dados, move |bot, deslocamento, _, cx| {
        if let Some(j) = janela.upgrade()
            && let Tela::Sessao(s) = &j.read(cx).tela
            && bot.continua_visivel(s)
        {
            bot.registrar_alvos(s);
        }
        cx.new(|_| PreviaDoBot { deslocamento, cor: bot.cor, nome: nome.clone() })
    })
}

pub(in crate::janela) fn destino(item: Stateful<Div>, s: &SessaoAberta, t: &Tarefa, cx: &mut Context<Janela>) -> Stateful<Div> {
    if !s.quadro.aceita_delegacao(t) {
        return item;
    }
    let id = t.id.clone();
    let alvo = id.clone();
    let revisao = s.quadro.revisao_da_tarefa(&id);
    let atualizada = t.atualizada_em;
    item.can_drop(move |valor, _, _| valor.downcast_ref::<BotEmArraste>().is_some_and(|b| b.aceita(&alvo, revisao, atualizada)))
        .drag_over::<BotEmArraste>(|estilo, b, _, _| estilo.border_2().border_color(b.cor).bg(tema::superficie_do_bot(b.cor)))
        .on_drop(cx.listener(move |j, b: &BotEmArraste, _, cx| {
            let Tela::Sessao(s) = &j.tela else { return };
            let Some(t) = s.quadro.tarefa(&id) else { return };
            if !b.continua_visivel(s)
                || !s.quadro.aceita_delegacao(t)
                || t.bot_id == b.id
                || !b.aceita(&id, s.quadro.revisao_da_tarefa(&id), t.atualizada_em)
            {
                return;
            }
            let edicao = TarefaEdicao { bot_id: Some(b.id.clone()), titulo: None, descricao: None, prioridade: None, template_id: None };
            j.pedir_na_tarefa(&id, move |api, credencial, id| api.editar_tarefa(credencial, id, &edicao), Janela::ao_mudar_tarefa, cx);
        }))
}

fn abrir_nova(j: &mut Janela, ambiente: &str, bot: &str, cx: &mut Context<Janela>) {
    let Tela::Sessao(s) = &j.tela else { return };
    if visivel(s).is_none() || s.quadro.ambiente(ambiente).is_none() || !s.bots.iter().any(|b| b.id == bot) {
        return;
    }
    if s.kanban_geral_aberto() {
        let credencial = s.credencial.clone();
        j.abrir_quadro(&credencial, ambiente.to_owned(), cx);
    }
    j.abrir_formulario_de_tarefa(None, cx);
    j.escolher_bot_da_tarefa(bot, cx);
}

fn iniciar_nova(j: &mut Janela, bot: &str, cx: &mut Context<Janela>) {
    let Tela::Sessao(s) = &mut j.tela else { return };
    let ambiente = match visivel(s) {
        Some(QuadroVisivel::Ambiente(id)) => id,
        Some(QuadroVisivel::Geral) => {
            if let [unico] = s.quadro.ambientes() {
                unico.id.clone()
            } else {
                if let Some(tela) = &mut s.pendencias {
                    tela.nova_para = Some(bot.to_owned());
                    tela.detalhe = None;
                    cx.notify();
                }
                return;
            }
        }
        None => return,
    };
    abrir_nova(j, &ambiente, bot, cx);
}

/// O espaço livre é um alvo separado. Uma tentativa de delegar um cartão
/// bloqueado nunca cai por baixo e abre o formulário por engano.
pub(in crate::janela) fn nova_tarefa(s: &SessaoAberta, coluna: ColunaDaTarefa, cx: &mut Context<Janela>) -> Option<Stateful<Div>> {
    if coluna != ColunaDaTarefa::Backlog || s.quadro.ambientes().is_empty() {
        return None;
    }
    let padrao = s.bots.iter().find(|b| Some(&b.id) == s.selecionado.as_ref()).or_else(|| s.bots.first())?.id.clone();
    let criar = div()
        .id("criar-no-backlog")
        .debug_selector(|| "criar-no-backlog".into())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .rounded_md()
        .py_2()
        .w_full()
        .bg(tema::superficie_do_bot(tema::destaque()))
        .cursor_pointer()
        .hover(|e| e.bg(tema::selecionado()))
        .child(texto_pequeno("+ Tarefa", tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD))
        .child(texto_pequeno("Arraste um bot", tema::texto_secundario()).w_full().text_center().whitespace_normal())
        .tooltip(dica("Solte um bot aqui para criar uma tarefa ou sobre um cartão avulso sem tentativas para trocar o responsável."))
        .on_click(cx.listener(move |j, _, _, cx| iniciar_nova(j, &padrao, cx)));
    Some(
        div()
            .id("soltar-bot")
            .flex_grow_1()
            .flex_shrink_0()
            .min_h(px(52.))
            .rounded_lg()
            .drag_over::<BotEmArraste>(|estilo, b, _, _| estilo.bg(tema::superficie_do_bot(b.cor)).border_2().border_color(b.cor))
            .on_drop(cx.listener(|j, b: &BotEmArraste, _, cx| {
                if let Tela::Sessao(s) = &j.tela
                    && b.continua_visivel(s)
                {
                    iniciar_nova(j, &b.id, cx);
                }
            }))
            .child(criar),
    )
}

pub(in crate::janela) fn escolher_ambiente(s: &SessaoAberta, bot: &str, cx: &mut Context<Janela>) -> Option<Stateful<Div>> {
    let b = s.bots.iter().find(|b| b.id == bot)?;
    let ambientes = s.quadro.ambientes().iter().enumerate().map(|(i, a)| {
        let id = a.id.clone();
        let bot = bot.to_owned();
        botao(("delegar-ambiente", i), a.nome.clone(), false)
            .flex_none()
            .debug_selector(move || format!("delegar-ambiente-{i}"))
            .on_click(cx.listener(move |j, _, _, cx| abrir_nova(j, &id, &bot, cx)))
    });
    Some(
        div()
            .id("escolher-ambiente")
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(tema::superficie_do_bot(cor_de(b)))
            .child(avatar(cor_de(b), 32., Olhar::Frente))
            .child(div().max_w(px(168.)).truncate().child(format!("Tarefa para {}", b.nome)))
            .child(div().id("destinos").flex_1().min_w_0().flex().gap_2().overflow_x_scroll().children(ambientes))
            .child(botao("cancelar-delegacao", "Cancelar", false).on_click(cx.listener(|j, _, _, cx| {
                if let Tela::Sessao(s) = &mut j.tela
                    && let Some(tela) = &mut s.pendencias
                {
                    tela.nova_para = None;
                    cx.notify();
                }
            }))),
    )
}
