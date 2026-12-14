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
use super::quadro::arraste::{self, Vista};
use super::quadro::delegar;
use super::{Janela, SessaoAberta, Tela, botao, texto_pequeno};
use crate::desenho::{Icone, icone};
use crate::tema;

/// A tela da lista, quando aberta.
pub(super) struct TelaDePendencias {
    rolagem: ScrollHandle,
    geral: bool,
    pub(super) detalhe: Option<String>,
    pub(super) nova_para: Option<String>,
    visiveis: std::collections::HashMap<awikabot_cliente::contrato::ColunaDaTarefa, usize>,
}

/// O texto da entrada na lateral e o título da tela.
const PRECISA_DE_VOCE: &str = "Precisa de você";

impl SessaoAberta {
    pub(super) fn kanban_geral_aberto(&self) -> bool {
        self.pendencias.as_ref().is_some_and(|p| p.geral)
    }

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
        self.abrir_lista(false, cx);
    }

    fn abrir_lista(&mut self, geral: bool, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.pendencias.as_ref().is_some_and(|t| t.geral == geral) {
            return;
        }
        self.fechar_formulario(cx);
        self.fechar_motores(cx);
        self.fechar_google(cx);
        self.fechar_formulario_do_quadro(cx);
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if geral {
            sessao.aviso_do_quadro = None;
        }
        sessao.pendencias =
            Some(TelaDePendencias { geral, detalhe: None, nova_para: None, visiveis: Default::default(), rolagem: ScrollHandle::new() });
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
        self.fechar_expo(cx);
        self.fechar_pendencias(cx);
        self.fechar_motores(cx);
        self.fechar_google(cx);
        self.fechar_formulario_do_quadro(cx);
        self.fechar_templates(cx);
        self.fechar_rotinas(cx);
        self.fechar_canal(cx);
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

    pub(super) fn entrada_kanban(&self, sessao: &SessaoAberta, recolhida: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let ativa = sessao.pendencias.as_ref().is_some_and(|t| t.geral);
        let resumo = sessao.quadro.resumo_do_kanban();
        let entrada = div()
            .id("kanban-geral")
            .debug_selector(|| "kanban-geral".into())
            .flex_none()
            .cursor_pointer()
            .when(ativa, |d| d.bg(tema::selecionado()).text_color(tema::texto_forte()))
            .hover(|s| s.bg(tema::sob_o_mouse()))
            .on_click(cx.listener(|j, _, _, cx| j.abrir_lista(true, cx)));
        if recolhida {
            return entrada
                .size(px(40.))
                .flex()
                .justify_center()
                .items_center()
                .rounded_md()
                .child(icone(Icone::Kanban, tema::destaque(), 18.))
                .tooltip(dica(format!("Kanban geral · {resumo}")));
        }
        entrada
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .justify_between()
            .items_center()
            .gap_x_2()
            .border_t_1()
            .border_color(tema::divisoria())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(icone(Icone::Kanban, tema::destaque(), 15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Kanban geral"),
            )
            .child(texto_pequeno(resumo, tema::texto_secundario()).whitespace_normal().debug_selector(|| "contagem-kanban".into()))
    }

    /// A seleção aponta para a tarefa. Se o canal avançar enquanto o painel
    /// estiver aberto, reencontramos o pedido pela etapa anterior.
    fn detalhe_do_kanban(sessao: &SessaoAberta, grupo: &awikabot_cliente::quadro::PedidoNoKanban<'_>, cx: &mut Context<Self>) -> gpui::Div {
        use awikabot_cliente::quadro::{codigo_do_pedido, rotulo_da_coluna};
        let t = grupo.atual;
        let bot = sessao.bots.iter().find(|b| b.id == t.bot_id);
        let cor = bot.map_or_else(tema::texto_secundario, super::cor_de);
        let fundo = tema::cartao_do_bot(cor);
        let ambiente = sessao.quadro.ambiente(&t.ambiente_id).map_or_else(|| "Ambiente indisponível".into(), |a| a.nome.clone());
        let origem = t.canal.as_ref().map_or_else(|| "Tarefa avulsa".to_owned(), |c| format!("Pedido {}", codigo_do_pedido(&c.pedido_id)));
        let nome = bot.map_or_else(|| "Bot indisponível".to_owned(), |b| b.nome.clone());
        let cartao = sessao.quadro.cartao(t, Some(&nome), &sessao.aprovacoes);
        let destino = Destino::Tarefa { tarefa_id: t.id.clone(), bot_id: t.bot_id.clone(), aprovacao_id: None };
        let etapas = grupo.anteriores.iter().copied().chain(std::iter::once(t)).enumerate().map(|(i, etapa)| {
            let alvo = Destino::Tarefa { tarefa_id: etapa.id.clone(), bot_id: etapa.bot_id.clone(), aprovacao_id: None };
            let titulo = sessao
                .bots
                .iter()
                .find(|b| b.id == etapa.bot_id)
                .map(super::desenho::nome_com_emblema)
                .unwrap_or_else(|| "Bot indisponível".into());
            let numero = etapa.canal.as_ref().map_or(i + 1, |origem| origem.etapa as usize);
            div()
                .id(("etapa-painel", i))
                .debug_selector(move || format!("etapa-painel-{i}"))
                .flex()
                .items_center()
                .gap_1()
                .p_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|estilo| estilo.bg(tema::selecionado()))
                .child(div().min_w_0().flex_1().truncate().child(format!("{numero} · {titulo}")))
                .child(texto_pequeno(rotulo_da_coluna(etapa.coluna), tema::texto_secundario()))
                .tooltip(dica(format!("Abrir etapa {numero} de {titulo}")))
                .on_click(cx.listener(move |j, _, _, cx| j.ir_ao_destino(alvo.clone(), cx)))
        });
        div()
            .w(px(232.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(tema::divisoria())
            .bg(tema::painel())
            .debug_selector(|| "painel-kanban".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .flex_none()
                    .child(texto_pequeno(origem, tema::texto_secundario()))
                    .child(
                        botao("recolher-detalhe", "Fechar painel", false)
                            .px_2()
                            .text_size(px(12.))
                            .debug_selector(|| "recolher-detalhe".into())
                            .on_click(cx.listener(|j, _, _, cx| j.selecionar_detalhe(None, cx))),
                    ),
            )
            .child(
                div()
                    .id("detalhes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(17.))
                            .line_height(px(22.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(tema::texto_forte())
                            .whitespace_normal()
                            .child(grupo.titulo()),
                    )
                    .child(texto_pequeno(ambiente, tema::texto_secundario()).flex_none().whitespace_normal())
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded_lg()
                            .p_2()
                            .bg(fundo)
                            .child(crate::desenho::avatar(cor, 40., crate::desenho::Olhar::Parado))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).truncate().child(nome))
                                    .child(texto_pequeno(rotulo_da_coluna(t.coluna), tema::legenda(fundo))),
                            ),
                    )
                    .when_some(cartao.selo, |d, selo| d.child(texto_pequeno(selo.rotulo().to_owned(), super::quadro::cor_do_selo(&selo))))
                    .when(t.canal.is_some(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(texto_pequeno("Etapas", tema::texto_secundario()))
                                .children(etapas),
                        )
                    })
                    .when(t.canal.is_none() && !t.descricao.trim().is_empty(), |d| {
                        d.child(div().flex_none().whitespace_normal().child(t.descricao.clone()))
                    })
                    .child(
                        texto_pequeno(
                            format!(
                                "Prioridade {}  ·  {} tentativa{}",
                                cartao.prioridade.unwrap_or("normal"),
                                t.tentativas,
                                if t.tentativas == 1 { "" } else { "s" }
                            ),
                            tema::texto_secundario(),
                        )
                        .whitespace_normal(),
                    ),
            )
            .child(
                div().flex_none().p_3().flex().flex_col().gap_2().children(arraste::botoes_do_painel(sessao, t, cx)).child(
                    botao("ir-a-tarefa", "Abrir tarefa", true)
                        .debug_selector(|| "ir-a-tarefa".into())
                        .on_click(cx.listener(move |j, _, _, cx| j.ir_ao_destino(destino.clone(), cx))),
                ),
            )
    }

    fn selecionar_detalhe(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if let Tela::Sessao(sessao) = &mut self.tela
            && let Some(tela) = &mut sessao.pendencias
            && tela.geral
        {
            tela.detalhe = id;
            tela.nova_para = None;
            cx.notify();
        }
    }

    fn kanban_geral(sessao: &SessaoAberta, tela: &TelaDePendencias, cx: &mut Context<Self>) -> gpui::Div {
        let quadro = &sessao.quadro;
        let grupos = quadro.colunas_do_kanban();
        let selecionado = tela.detalhe.as_ref().and_then(|id| {
            grupos.iter().flat_map(|(_, coluna)| coluna).find(|g| g.atual.id == *id || g.anteriores.iter().any(|t| t.id == *id))
        });
        let painel = selecionado.map(|grupo| Self::detalhe_do_kanban(sessao, grupo, cx));
        let id_selecionado = selecionado.map(|g| g.atual.id.clone());
        // Quando só uma coluna tem cartões, há espaço para mantê-los com a largura
        // normal. Com várias, até seis precisam caber lado a lado na janela de 960.
        const LARGURA_NORMAL: f32 = 192.;
        let minimo_com_cartoes = if grupos.iter().filter(|(_, g)| !g.is_empty()).count() > 1 { 108. } else { LARGURA_NORMAL };
        let colunas = grupos
            .into_iter()
            .enumerate()
            .map(|(n, (coluna, grupos))| {
                let total = grupos.len();
                // Um servidor cheio pode reunir dezenas de milhares de tarefas.
                const PAGINA: usize = 40;
                let limite = tela.visiveis.get(&coluna).copied().unwrap_or(PAGINA);
                let mais = (total > limite).then(|| {
                    botao(("mais-kanban", n), "Mostrar mais", false).flex_none().on_click(cx.listener(move |j, _, _, cx| {
                        if let Tela::Sessao(s) = &mut j.tela
                            && let Some(t) = s.pendencias.as_mut().filter(|t| t.geral)
                        {
                            t.visiveis.insert(coluna, limite + PAGINA);
                            cx.notify();
                        }
                    }))
                });
                let cartoes = grupos
                    .into_iter()
                    .take(limite)
                    .enumerate()
                    .map(|(i, grupo)| {
                        let t = grupo.atual;
                        let destino = Destino::Tarefa { tarefa_id: t.id.clone(), bot_id: t.bot_id.clone(), aprovacao_id: None };
                        let ambiente = quadro.ambiente(&t.ambiente_id).map_or_else(|| "Ambiente indisponível".into(), |a| a.nome.clone());
                        let bot = sessao.bots.iter().find(|b| b.id == t.bot_id);
                        let nome = bot.map(super::desenho::nome_com_emblema);
                        let cartao = quadro.cartao(t, nome.as_deref(), &sessao.aprovacoes);
                        let cor = bot.map_or_else(tema::texto_secundario, super::cor_de);
                        let fundo = tema::cartao_do_bot(cor);
                        let numero = t.canal.as_ref().map(|c| {
                            let codigo = awikabot_cliente::quadro::codigo_do_pedido(&c.pedido_id);
                            texto_pequeno(format!("Pedido {codigo}"), tema::legenda(fundo)).font_weight(gpui::FontWeight::SEMIBOLD)
                        });
                        let anteriores = grupo.anteriores.iter().enumerate().map(|(j, anterior)| {
                            let bot = sessao.bots.iter().find(|b| b.id == anterior.bot_id);
                            let nome = bot.map(super::desenho::nome_com_emblema).unwrap_or_else(|| "Bot indisponível".into());
                            let alvo =
                                Destino::Tarefa { tarefa_id: anterior.id.clone(), bot_id: anterior.bot_id.clone(), aprovacao_id: None };
                            let posicao = anterior.canal.as_ref().map_or(0, |c| c.etapa);
                            div()
                                .id(SharedString::from(format!("etapa-{}", anterior.id)))
                                .debug_selector(move || format!("anterior-{n}-{i}-{j}"))
                                .flex()
                                .items_center()
                                .gap_1()
                                .rounded_sm()
                                .hover(|s| s.bg(tema::selecionado()))
                                .child(
                                    texto_pequeno(format!("{posicao} · {nome}"), tema::legenda(fundo))
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .line_clamp(2)
                                        .text_ellipsis(),
                                )
                                .child(texto_pequeno("✓", tema::estado_ok()))
                                .tooltip(dica(format!("Abrir etapa concluída · {nome}")))
                                .on_click(cx.listener(move |janela, _, _, cx| {
                                    cx.stop_propagation();
                                    janela.ir_ao_destino(alvo.clone(), cx);
                                }))
                        });
                        let responsavel = match &t.canal {
                            Some(origem) => format!("{} · {}", origem.etapa, cartao.de_quem),
                            None => cartao.de_quem,
                        };
                        let escolhido = id_selecionado.as_ref() == Some(&t.id);
                        let alvo = (!escolhido).then(|| t.id.clone());
                        let detalhes = div()
                            .id("detalhes-do-cartao")
                            .debug_selector(move || format!("detalhes-{n}-{i}"))
                            .flex_none()
                            .w(px(22.))
                            .h(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .cursor_pointer()
                            .text_color(tema::legenda(fundo))
                            .hover(|s| s.bg(tema::elevado()))
                            .child("•••")
                            .tooltip(dica(if escolhido { "Fechar painel" } else { "Ver detalhes no painel" }))
                            .on_click(cx.listener(move |janela, _, _, cx| {
                                cx.stop_propagation();
                                janela.selecionar_detalhe(alvo.clone(), cx);
                            }));
                        let item = div()
                            .id(SharedString::from(format!("geral-{}", t.id)))
                            .debug_selector(move || format!("geral-{n}-{i}"))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .rounded_lg()
                            .p_2()
                            .bg(fundo)
                            .border_l_2()
                            .border_color(cor)
                            .cursor_pointer()
                            .hover(move |s| s.bg(fundo.blend(cor.opacity(0.09))))
                            .when(escolhido, |d| d.border_2().border_color(cor))
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .items_center()
                                    .child(texto_pequeno(ambiente, tema::legenda(fundo)).min_w_0().flex_1().truncate())
                                    .child(detalhes),
                            )
                            .children(numero)
                            .child(
                                div()
                                    .whitespace_normal()
                                    .text_color(tema::texto_forte())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(grupo.titulo()),
                            )
                            .children(anteriores)
                            .child(
                                texto_pequeno(responsavel.clone(), tema::legenda(fundo))
                                    .min_w_0()
                                    .whitespace_normal()
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .id("responsavel")
                                    .tooltip(dica(responsavel)),
                            )
                            .children(cartao.selo.map(|s| texto_pequeno(s.rotulo().to_owned(), super::quadro::cor_do_selo(&s))))
                            .on_click(cx.listener(move |j, _, _, cx| j.ir_ao_destino(destino.clone(), cx)));
                        let item = delegar::destino(item, sessao, t, cx);
                        arraste::cartao(item, sessao, t, Vista::Geral)
                    })
                    .collect::<Vec<_>>();
                // As colunas vazias cedem mais espaço do que as que têm cartões.
                let seletor = format!("destino-geral-{}", awikabot_cliente::quadro::valor_da_coluna(coluna));
                let base = div()
                    .debug_selector(move || seletor)
                    .flex_auto()
                    .w(px(LARGURA_NORMAL))
                    .min_w(px(if total == 0 { 92. } else { minimo_com_cartoes }))
                    .when(total == 0, |mut d| {
                        d.style().flex_shrink = Some(4.);
                        d
                    })
                    .h_full()
                    .flex()
                    .flex_col()
                    .rounded_lg()
                    .bg(tema::painel())
                    .child(arraste::cabecalho(coluna, total))
                    .child(
                        div()
                            .id(("coluna-geral", n))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_2()
                            .pb_2()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(cartoes)
                            .children(mais)
                            .children(delegar::nova_tarefa(sessao, coluna, cx)),
                    );
                arraste::coluna(base, sessao, coluna, Vista::Geral, cx)
            })
            .collect::<Vec<_>>();
        let aviso = match sessao.carga_do_quadro {
            Carga::Falhou => Some("Quadro incompleto. Tentando reconectar…"),
            Carga::Carregando => Some("Carregando tarefas…"),
            Carga::Pronta if quadro.tarefas().is_empty() => Some("Crie uma tarefa em um ambiente para vê-la aqui."),
            Carga::Pronta => None,
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(icone(Icone::Kanban, tema::destaque(), 19.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(16.))
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Kanban geral"),
                    )
                    .child(texto_pequeno("Todos os ambientes", tema::texto_secundario()))
                    .child(botao("fechar-geral", "Fechar", false).on_click(cx.listener(|j, _, _, cx| j.fechar_pendencias(cx)))),
            )
            .children(tela.nova_para.as_deref().and_then(|id| delegar::escolher_ambiente(sessao, id, cx)))
            .children(aviso.map(|t| texto_pequeno(t, tema::estado_de_aviso()).px_3().pt_2()))
            .children(sessao.aviso_do_quadro.clone().map(|t| texto_pequeno(t, tema::estado_de_erro()).px_3().pt_2()))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .min_w_0()
                            .id("colunas-gerais")
                            .debug_selector(|| "colunas-gerais".into())
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .gap_2()
                            .p_3()
                            .overflow_x_scroll()
                            .children(colunas),
                    )
                    .children(painel),
            )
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
        let aberta = sessao.pendencias.as_ref().is_some_and(|t| !t.geral);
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
            .child(icone(Icone::Pendencias, cor, 15.))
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
        if tela.geral {
            return Self::kanban_geral(sessao, tela, cx);
        }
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
