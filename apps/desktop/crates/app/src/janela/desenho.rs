//! Os controles comuns da janela e o desenho da barra lateral, da conversa e dos cartões.

use std::time::Duration;

use awikabot_cliente::aprovacoes::{Item, Situacao, intercalar, rotulo_do_desfecho, situacao_do_bot};
use awikabot_cliente::catalogo::{motor_e_modelo, nome_do_motor};
use awikabot_cliente::contrato::{
    Aprovacao, AprovacaoEstado, Bot, ColunaDaTarefa, DecisaoAprovacaoDecisao, Mensagem, MensagemEstado, MensagemPapel,
};
use awikabot_cliente::cor_do_bot::cor_do_bot;
use awikabot_cliente::fluxo::Conexao;
use awikabot_cliente::quadro::frase_da_tarefa_do_bot_em;
use awikabot_cliente::recarga::Carga;
use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, App, Context, ElementId, Entity, FocusHandle, Focusable, SharedString, Window, div,
    prelude::*, px,
};

use super::{AcionarBotao, CONTEXTO_DA_DECISAO, Janela, Lugar, SessaoAberta, no_fim, respondendo};
use crate::campo::CampoDeTexto;
use crate::desenho::{self, Icone, Olhar};
use crate::tema;

// --- Desenho ------------------------------------------------------------------

pub(crate) fn botao(id: impl Into<ElementId>, rotulo: impl Into<SharedString>, principal: bool) -> gpui::Stateful<gpui::Div> {
    let base = div().id(id).h(px(30.)).px_3().flex().items_center().justify_center().rounded_md().cursor_pointer().child(rotulo.into());
    if principal {
        base.bg(tema::destaque()).text_color(tema::texto_no_destaque()).font_weight(gpui::FontWeight::SEMIBOLD)
    } else {
        base.bg(tema::elevado()).border_1().border_color(tema::borda_de_controle()).hover(|estilo| estilo.bg(tema::sob_o_mouse()))
    }
}

pub(super) fn rotulo_do_campo(texto: &'static str) -> gpui::Div {
    div().text_size(px(tema::TAMANHO_PEQUENO)).text_color(tema::texto_secundario()).child(texto)
}

pub(crate) fn texto_pequeno(texto: impl Into<SharedString>, cor: gpui::Rgba) -> gpui::Div {
    div().text_size(px(tema::TAMANHO_PEQUENO)).text_color(cor).child(texto.into())
}

/// Um campo do formulário: rótulo, o campo, uma explicação e o erro de validação, se houver.
pub(super) fn campo_do_formulario(
    rotulo: &'static str,
    campo: &Entity<CampoDeTexto>,
    explicacao: Option<&'static str>,
    erro: Option<&String>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(rotulo_do_campo(rotulo))
        .child(campo.clone())
        .children(explicacao.map(|texto| texto_pequeno(texto, tema::texto_apagado())))
        .children(erro.map(|texto| texto_pequeno(texto.clone(), tema::estado_de_erro())))
}

fn rotulo_do_estado(mensagem: &Mensagem) -> Option<(&'static str, gpui::Rgba)> {
    match mensagem.estado {
        MensagemEstado::Completa => None,
        MensagemEstado::EmAndamento => Some(("Respondendo…", tema::texto_secundario())),
        MensagemEstado::Parada => Some(("Resposta interrompida", tema::estado_de_aviso())),
        MensagemEstado::Falhou => Some(("A resposta falhou", tema::estado_de_erro())),
    }
}

/// A largura da barra dos bots aberta e recolhida.
pub(super) const LARGURA_DA_BARRA: f32 = 240.;
pub(super) const LARGURA_DA_BARRA_RECOLHIDA: f32 = 56.;
/// Quanto a barra leva para mudar de largura.
const TROCA_DA_BARRA: Duration = Duration::from_millis(220);

/// O texto que aparece ao parar o mouse num botão sem rótulo.
struct Dica(SharedString);

impl Render for Dica {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::borda_de_controle())
            .text_size(px(tema::TAMANHO_PEQUENO))
            .text_color(tema::texto())
            .child(self.0.clone())
    }
}

pub(super) fn dica(texto: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let texto = texto.into();
    move |_, cx| cx.new(|_| Dica(texto.clone())).into()
}

/// Um botão só com ícone. O nome dele vem na dica.
fn botao_de_icone(id: impl Into<ElementId>, icone: Icone, nome: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
        .child(desenho::icone(icone, tema::texto_secundario(), 16.))
        .tooltip(dica(nome))
}

pub(super) fn cor_de(bot: &Bot) -> gpui::Rgba {
    tema::cor_de_bot(cor_do_bot(bot))
}

/// Para onde o bot olha na lista: para a pessoa, quando espera por ela; para a frente,
/// quando responde.
fn olhar_na_lista(situacao: Option<Situacao>) -> Olhar {
    match situacao {
        Some(Situacao::AguardandoAprovacao) => Olhar::Cima,
        Some(Situacao::Respondendo) => Olhar::Frente,
        None => Olhar::Parado,
    }
}

fn indicador(estado: Situacao, cor: gpui::Rgba) -> gpui::Div {
    let tinta = match estado {
        Situacao::AguardandoAprovacao => tema::estado_de_aviso(),
        Situacao::Respondendo => cor,
    };
    div().flex_none().size(px(8.)).rounded_full().bg(tinta)
}

/// O avatar flutua enquanto o bot responde.
fn avatar_do_bot(id: impl Into<ElementId>, bot: &Bot, situacao: Option<Situacao>, largura: f32) -> AnyElement {
    let figura = desenho::avatar(cor_de(bot), largura, olhar_na_lista(situacao));
    let figura =
        if situacao == Some(Situacao::Respondendo) { desenho::flutuando(id, figura).into_any_element() } else { figura.into_any_element() };
    com_emblema(bot, figura, 12.)
}

fn com_emblema(bot: &Bot, figura: AnyElement, tamanho: f32) -> AnyElement {
    let Some(p) = &bot.especialidade else { return figura };
    div()
        .relative()
        .flex_none()
        .child(figura)
        .child(
            div()
                .absolute()
                .bottom_0()
                .right(px(-4.))
                .rounded_full()
                .bg(tema::elevado())
                .size(px(tamanho + 5.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(tamanho))
                .text_color(tema::texto_forte())
                .child(p.emblema.clone()),
        )
        .into_any_element()
}

pub(super) fn nome_com_emblema(bot: &Bot) -> String {
    bot.especialidade.as_ref().map_or_else(|| bot.nome.clone(), |p| format!("{} {}", p.emblema, bot.nome))
}

fn cor_do_desfecho(estado: AprovacaoEstado) -> gpui::Rgba {
    match estado {
        AprovacaoEstado::Aprovada => tema::estado_ok(),
        AprovacaoEstado::Negada => tema::estado_de_erro(),
        AprovacaoEstado::Expirada | AprovacaoEstado::Pendente => tema::estado_de_aviso(),
    }
}

impl Janela {
    /// A barra dos bots. Aberta, cada linha tem o bot, o nome e o que o bot está fazendo;
    /// recolhida, só os bots, com o nome na dica. Os botões e as linhas têm os mesmos nomes
    /// de teste nas duas, e o clique numa linha faz o mesmo.
    pub(super) fn desenhar_lateral(&self, sessao: &SessaoAberta, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let recolhida = self.barra_recolhida;
        let (antes, largura) =
            if recolhida { (LARGURA_DA_BARRA, LARGURA_DA_BARRA_RECOLHIDA) } else { (LARGURA_DA_BARRA_RECOLHIDA, LARGURA_DA_BARRA) };
        // Abaixo desta altura, cinco ambientes e o rodapé em coluna deixam menos de dois bots à vista.
        let compacta = window.viewport_size().height < px(540.);
        let conteudo = if recolhida { self.desenhar_trilho(sessao, cx) } else { self.desenhar_lista(sessao, compacta, cx) };
        // O conteúdo já tem a largura final; a barra o descobre ou o cobre enquanto muda de largura.
        let barra = div()
            .debug_selector(|| "barra-de-bots".into())
            .w(px(largura))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .bg(tema::painel())
            .border_r_1()
            .border_color(tema::divisoria())
            .child(conteudo.w(px(largura - 1.)).flex_none().h_full());
        if !self.barra_alternada {
            return barra.into_any_element();
        }
        // Um id por estado: cada troca começa uma animação nova. Com o sistema pedindo menos
        // movimento, a GPUI desenha direto a largura final.
        barra
            .with_animation(
                ("troca-da-barra", usize::from(recolhida)),
                Animation::new(TROCA_DA_BARRA).with_easing(gpui::ease_out_quint()).with_max_fps(60.),
                move |barra, t| barra.w(px(antes + (largura - antes) * t)),
            )
            .into_any_element()
    }

    fn estado_da_conexao(sessao: &SessaoAberta) -> (&'static str, gpui::Rgba) {
        match sessao.conexao {
            Some(Conexao::Conectada) => ("Conectado", tema::estado_ok()),
            Some(Conexao::Reconectando) => ("Reconectando…", tema::estado_de_aviso()),
            None => ("Conectando…", tema::texto_secundario()),
        }
    }

    fn botao_de_alternar_a_barra(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (icone, nome) = if self.barra_recolhida { (Icone::Abrir, "Abrir a barra") } else { (Icone::Recolher, "Recolher a barra") };
        botao_de_icone("recolher-barra", icone, nome)
            .debug_selector(|| "recolher-barra".into())
            .on_click(cx.listener(|janela, _, _, cx| janela.alternar_barra(cx)))
    }

    fn desenhar_lista(&self, sessao: &SessaoAberta, compacta: bool, cx: &mut Context<Self>) -> gpui::Div {
        let (estado, cor) = Self::estado_da_conexao(sessao);
        let credencial = sessao.credencial.clone();
        // Com o quadro aberto, o destaque da lateral é do ambiente, não do bot.
        let na_conversa = matches!(sessao.lugar, Lugar::Conversa);
        let bots = sessao.bots.iter().enumerate().map(|(indice, bot)| {
            let escolhido = na_conversa && sessao.selecionado.as_deref() == Some(bot.id.as_str());
            let (credencial, id) = (credencial.clone(), bot.id.clone());
            // Bot parado à espera da pessoa vem antes de "respondendo": é o que ela precisa saber.
            let situacao = situacao_do_bot(bot, &sessao.aprovacoes);
            let cor = cor_de(bot);
            let fundo = tema::superficie_do_bot(cor);
            let rotulo = situacao.map_or_else(
                || bot.especialidade.as_ref().map_or_else(|| nome_do_motor(sessao.catalogo.as_ref(), &bot.motor), |p| p.titulo.clone()),
                |s| s.rotulo().to_owned(),
            );
            let legenda = if escolhido { tema::legenda(fundo) } else { tema::legenda(tema::painel()) };
            let linha = div()
                .id(("bot", indice))
                .debug_selector(move || format!("bot-{indice}"))
                .mx_2()
                .my(px(if compacta { 1. } else { 2. }))
                .h(px(if compacta { 44. } else { 48. }))
                .px_1p5()
                .rounded_lg()
                .flex()
                .items_center()
                .gap_2p5()
                .cursor_pointer()
                .when(escolhido, |linha| linha.bg(fundo).border_1().border_color(cor.opacity(0.36)))
                .when(!escolhido, |linha| linha.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
                .child(avatar_do_bot(("flutua", indice), bot, situacao, if compacta { 36. } else { 41. }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.))
                                .text_color(tema::texto_forte())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(bot.nome.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when_some(situacao, |linha, estado| linha.child(indicador(estado, cor)))
                                .child(texto_pequeno(rotulo, legenda).min_w_0().truncate()),
                        ),
                )
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_na_lista(&credencial, id.clone(), cx)));
            super::quadro::delegar::origem(linha, sessao, bot, cx)
        });

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_2p5()
                    .py(px(if compacta { 4. } else { 6. }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(div().flex().items_center().gap_1p5().child(desenho::orquestrador(if compacta { 38. } else { 46. })).child(
                        div().text_size(px(17.)).text_color(tema::texto_forte()).font_weight(gpui::FontWeight::BOLD).child("awikabot"),
                    ))
                    .child(
                        botao("novo-bot", "Novo bot", true)
                            .px_2()
                            .rounded_lg()
                            .debug_selector(|| "novo-bot".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario(None, cx))),
                    ),
            )
            .child(
                div()
                    .id("lista-de-bots")
                    .debug_selector(|| "lista-de-bots".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .py_1()
                    .children(bots),
            )
            // Entre os bots e os ambientes: a lista de bots cede o espaço, e o que está embaixo não sai do lugar.
            .when(compacta, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .child(self.entrada_kanban(sessao, true, cx))
                        .child(self.desenhar_entrada_de_pendencias(sessao, false, cx).flex_1()),
                )
            })
            .when(!compacta, |d| {
                d.child(self.entrada_kanban(sessao, false, cx)).child(self.desenhar_entrada_de_pendencias(sessao, false, cx))
            })
            // Ancorada embaixo: o topo da lateral e o rodapé ficam onde as provas visuais clicam.
            .child(self.desenhar_ambientes(sessao, compacta, cx))
            .child(
                div()
                    .px_3()
                    .py(px(if compacta { 8. } else { 12. }))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(compacta, |rodape| rodape.gap_1())
                    .border_t_1()
                    .border_color(tema::divisoria())
                    .children(self.atualizacao.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().size(px(7.)).rounded_full().bg(cor))
                                    .child(texto_pequeno(estado, cor).min_w_0().truncate()),
                            )
                            .child(self.botao_de_alternar_a_barra(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when(!compacta, |acoes| acoes.flex_col())
                            .child(
                                botao("motores", "Motores", false)
                                    .gap_2()
                                    .child(desenho::icone(Icone::Motores, tema::texto_secundario(), 15.))
                                    .when(compacta, |botao| botao.flex_1())
                                    .debug_selector(|| "motores".into())
                                    .when(sessao.motores.is_some(), |botao| botao.bg(tema::selecionado()).text_color(tema::texto_forte()))
                                    .on_click(cx.listener(|janela, _, _, cx| janela.abrir_motores(cx))),
                            )
                            .child(
                                botao("desparear", "Desparear", false)
                                    .when(compacta, |botao| botao.flex_1())
                                    .bg(tema::painel())
                                    .border_color(tema::painel())
                                    .gap_2()
                                    .child(desenho::icone(Icone::Desparear, tema::texto_secundario(), 14.))
                                    .debug_selector(|| "desparear".into())
                                    .on_click(cx.listener(|janela, _, _, cx| janela.desparear(cx))),
                            ),
                    ),
            )
    }

    /// A barra recolhida: o orquestrador, o "Novo bot" e um bot por bot, com uma marca no
    /// que espera pela pessoa. O aviso de versão nova não cabe aqui: aparece quando a barra abre.
    fn desenhar_trilho(&self, sessao: &SessaoAberta, cx: &mut Context<Self>) -> gpui::Div {
        let (estado, cor) = Self::estado_da_conexao(sessao);
        let credencial = sessao.credencial.clone();
        let na_conversa = matches!(sessao.lugar, Lugar::Conversa);
        let bots = sessao.bots.iter().enumerate().map(|(indice, bot)| {
            let escolhido = na_conversa && sessao.selecionado.as_deref() == Some(bot.id.as_str());
            let (credencial, id) = (credencial.clone(), bot.id.clone());
            let situacao = situacao_do_bot(bot, &sessao.aprovacoes);
            let nome: SharedString = match situacao {
                Some(situacao) => format!("{} · {}", bot.nome, situacao.rotulo()).into(),
                None => bot.nome.clone().into(),
            };
            // A marca não pisca: um desenho parado não redesenha a janela.
            let marca = (situacao == Some(Situacao::AguardandoAprovacao)).then(|| {
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .size(px(9.))
                    .rounded_full()
                    .bg(tema::estado_de_aviso())
                    .border_2()
                    .border_color(tema::painel())
            });
            let linha = div()
                .id(("bot", indice))
                .debug_selector(move || format!("bot-{indice}"))
                .relative()
                .flex_none()
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .when(escolhido, |linha| linha.bg(tema::superficie_do_bot(cor_de(bot))).border_1().border_color(cor_de(bot).opacity(0.36)))
                .when(!escolhido, |linha| linha.hover(|estilo| estilo.bg(tema::sob_o_mouse())))
                .child(avatar_do_bot(("flutua", indice), bot, situacao, 35.))
                .children(marca)
                .tooltip(dica(nome))
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_na_lista(&credencial, id.clone(), cx)));
            super::quadro::delegar::origem(linha, sessao, bot, cx)
        });

        div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .py_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(tema::divisoria())
                    .child(desenho::orquestrador(39.))
                    .child(
                        botao_de_icone("novo-bot", Icone::Mais, "Novo bot")
                            .bg(tema::elevado())
                            .border_1()
                            .border_color(tema::borda_de_controle())
                            .debug_selector(|| "novo-bot".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario(None, cx))),
                    ),
            )
            .child(
                div()
                    .id("lista-de-bots")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .py_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .children(bots),
            )
            .child(self.entrada_kanban(sessao, true, cx))
            .child(div().w_full().py_1().flex().justify_center().child(self.desenhar_entrada_de_pendencias(sessao, true, cx)))
            .child(
                div()
                    .w_full()
                    .py_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(tema::divisoria())
                    .child(
                        div()
                            .id("estado-da-conexao")
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(8.)).rounded_full().bg(cor))
                            .tooltip(dica(estado)),
                    )
                    .child(self.botao_de_alternar_a_barra(cx))
                    .child(
                        botao_de_icone("desparear", Icone::Desparear, "Desparear")
                            .debug_selector(|| "desparear".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.desparear(cx))),
                    ),
            )
    }

    /// Uma mensagem da conversa. `de_quem_pede` é o nome de quem escreveu ao bot: a pessoa, na
    /// conversa dele, ou a tarefa, na conversa dela.
    pub(super) fn desenhar_mensagem(
        mensagem: &Mensagem,
        nome_do_bot: &str,
        cor_do_bot: gpui::Rgba,
        de_quem_pede: &'static str,
        pedidos: &[&Aprovacao],
    ) -> gpui::Div {
        let da_pessoa = mensagem.papel == MensagemPapel::Usuario;
        let quem = if da_pessoa {
            texto_pequeno(de_quem_pede, tema::legenda(tema::fundo_da_pergunta())).font_weight(gpui::FontWeight::SEMIBOLD)
        } else {
            div().flex().items_center().gap_1p5().child(desenho::avatar(cor_do_bot, 28., Olhar::Parado)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(tema::texto_forte())
                    .child(nome_do_bot.to_owned()),
            )
        };
        // Enquanto a resposta chega, o guia e o bot percorrem a trilha de luz.
        let estado = rotulo_do_estado(mensagem).map(|(texto, cor)| {
            if mensagem.estado == MensagemEstado::EmAndamento
                && pedidos.iter().any(|pedido| pedido.estado == AprovacaoEstado::Pendente && pedido.mensagem_id == mensagem.id)
            {
                return texto_pequeno("Resposta em pausa até sua decisão", tema::estado_de_aviso())
                    .debug_selector(|| "resposta-em-pausa".into());
            }
            let linha = div().flex().items_center().gap_2();
            let linha = if mensagem.estado == MensagemEstado::EmAndamento {
                let id = SharedString::from(format!("carregando-{}", mensagem.id));
                linha.child(desenho::trem(id, cor_do_bot, 38.))
            } else {
                linha
            };
            linha.child(texto_pequeno(texto, cor))
        });
        let bloco = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .when(da_pessoa, |bloco| {
                bloco
                    .debug_selector(|| "pergunta".into())
                    .max_w(gpui::relative(0.86))
                    .px_4()
                    .py_2p5()
                    .rounded_xl()
                    .rounded_tr_sm()
                    .bg(tema::fundo_da_pergunta())
            })
            .when(!da_pessoa, |bloco| bloco.w_full().gap_2())
            .child(quem)
            .when(!mensagem.texto.is_empty(), |bloco| {
                bloco.child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(if da_pessoa { tema::texto_forte() } else { tema::texto() })
                        .child(mensagem.texto.clone()),
                )
            })
            .children(estado);
        div().w_full().min_w_0().flex_none().flex().flex_col().when(da_pessoa, |linha| linha.items_end()).child(bloco)
    }

    /// Um botão do cartão de aprovação. Decide pelo clique e, com o teclado nele, por Enter ou
    /// Espaço; a borda mostra onde o teclado está. O pedido que ele decide é o do cartão em que foi
    /// desenhado, e só esse: o id vai preso ao botão, não à posição dele na tela.
    fn botao_de_decisao(
        base: gpui::Stateful<gpui::Div>,
        foco: &FocusHandle,
        aprovacao_id: &str,
        decisao: DecisaoAprovacaoDecisao,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (do_clique, do_teclado) = (aprovacao_id.to_owned(), aprovacao_id.to_owned());
        base.border_2()
            .on_click(cx.listener(move |janela, _, _, cx| janela.decidir(do_clique.clone(), decisao, cx)))
            .key_context(CONTEXTO_DA_DECISAO)
            .track_focus(foco)
            .focus(|estilo| estilo.border_color(tema::texto_forte()))
            .on_action(cx.listener(move |janela, _: &AcionarBotao, _, cx| janela.decidir(do_teclado.clone(), decisao, cx)))
    }

    /// O cartão de um pedido de aprovação. Enquanto pendente, mostra o pedido inteiro e os dois
    /// botões: é o que está escrito aqui que a pessoa aprova. Depois de resolvido, vira uma linha.
    /// Só tem botões o cartão que `cartoes_com_botoes` listou para este desenho: é de lá que vem o
    /// foco deles, e sem foco não há botão.
    pub(super) fn desenhar_aprovacao(
        &self,
        sessao: &SessaoAberta,
        aprovacao: &Aprovacao,
        indice: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        if let Some(desfecho) = rotulo_do_desfecho(aprovacao.estado) {
            return div()
                .w_full()
                .min_w_0()
                .flex_none()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .debug_selector(|| "pedido-resolvido".into())
                .child(texto_pequeno(desfecho, cor_do_desfecho(aprovacao.estado)).flex_none())
                .child(texto_pequeno(aprovacao.ferramenta.clone(), tema::texto_secundario()).flex_none())
                .child(texto_pequeno(aprovacao.resumo.clone(), tema::texto_apagado()).flex_1().min_w_0().truncate());
        }

        let enviando = sessao.decidindo.contains(&aprovacao.id);
        let botoes = if enviando {
            div().child(texto_pequeno("Enviando a decisão…", tema::texto_secundario()))
        } else if let Some(foco) = sessao.foco_dos_cartoes.get(&aprovacao.id) {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Self::botao_de_decisao(
                    botao(("aprovar", indice), "Aprovar", true).border_color(tema::destaque()).debug_selector(|| "aprovar".into()),
                    &foco.aprovar,
                    &aprovacao.id,
                    DecisaoAprovacaoDecisao::Aprovar,
                    cx,
                ))
                .child(Self::botao_de_decisao(
                    botao(("negar", indice), "Negar", false).debug_selector(|| "negar".into()),
                    &foco.negar,
                    &aprovacao.id,
                    DecisaoAprovacaoDecisao::Negar,
                    cx,
                ))
        } else {
            div()
        };
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::estado_de_aviso())
            .debug_selector(|| "pedido-pendente".into())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Pedido de aprovação"))
                    .child(texto_pequeno(aprovacao.ferramenta.clone(), tema::texto_secundario())),
            )
            // O pedido inteiro, com as quebras de linha dele; um pedido longo rola dentro do cartão.
            .child(
                div()
                    .id(("resumo", indice))
                    .w_full()
                    .min_w_0()
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .text_color(tema::texto())
                    .child(aprovacao.resumo.clone()),
            )
            .child(botoes)
            .child(texto_pequeno("Sem resposta, o pedido expira e a ação não roda.", tema::texto_secundario()))
    }

    pub(super) fn desenhar_conversa(&self, sessao: &SessaoAberta, descendo: bool, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let bot = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id));
        let aviso = sessao
            .aviso
            .clone()
            .map(|texto| div().px_4().pb_2().text_color(tema::estado_de_aviso()).debug_selector(|| "aviso-da-sessao".into()).child(texto));
        // A recusa do último envio é só deste bot: a de outro fica com ele.
        let recusa = bot
            .and_then(|bot| sessao.avisos_de_envio.get(&bot.id))
            .cloned()
            .map(|texto| div().px_4().pb_2().text_color(tema::estado_de_aviso()).debug_selector(|| "aviso-do-envio".into()).child(texto));
        let Some(bot) = bot else {
            // Sem bot não há conversa, mas o aviso da sessão continua valendo: é assim que a pessoa
            // sabe, por exemplo, que o ambiente em que estava foi apagado em outro aparelho.
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .items_center()
                        .justify_center()
                        .text_color(tema::texto_secundario())
                        .child(desenho::orquestrador(139.))
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(tema::texto_forte())
                                .child("Seu primeiro bot"),
                        )
                        .child("Use “Novo bot” para escolher uma especialidade."),
                )
                .children(aviso);
        };

        let cor_do_bot = cor_de(bot);
        // No alto da conversa, o avatar conta o que houve por último: espera, responde, falhou
        // ou foi parado.
        let situacao = situacao_do_bot(bot, &sessao.aprovacoes);
        let olhar = match (situacao, sessao.conversa.mensagens.last().map(|ultima| ultima.estado)) {
            (Some(situacao), _) => olhar_na_lista(Some(situacao)),
            (None, Some(MensagemEstado::Falhou)) => Olhar::Xis,
            (None, Some(MensagemEstado::Parada)) => Olhar::Fechados,
            (None, Some(MensagemEstado::EmAndamento)) => Olhar::Frente,
            _ => Olhar::Parado,
        };
        let compacta = window.viewport_size().height < px(540.);
        let figura = desenho::retrato(cor_do_bot, if compacta { 63. } else { 82. }, olhar);
        let figura = if olhar == Olhar::Frente {
            desenho::flutuando("flutua-no-alto", figura).into_any_element()
        } else {
            figura.into_any_element()
        };
        // Só os pedidos feitos nesta conversa: o de uma tarefa que o bot roda se decide na tarefa.
        let da_conversa = sessao.aprovacoes.da_conversa_do_bot(&bot.id);
        let itens = intercalar(&sessao.conversa.mensagens, &da_conversa);
        let itens = itens.iter().enumerate().map(|(indice, item)| match item {
            Item::Mensagem(mensagem) => Self::desenhar_mensagem(mensagem, &bot.nome, cor_do_bot, "Você", &da_conversa),
            Item::Aprovacao(aprovacao) => self.desenhar_aprovacao(sessao, aprovacao, indice, cx),
        });
        let itens: Vec<gpui::Div> = itens.collect();
        // Só sugerir a primeira mensagem depois que o histórico chegou.
        let vazia = !sessao.leitura.abrir_no_fim && itens.is_empty() && bot.tarefa_ativa.is_none() && !sessao.conversa.tem_mais;
        // O bot está rodando uma tarefa: a conversa dele diz qual, e se ela espera a pessoa, e leva
        // até lá. O cartão do pedido, com os botões, só existe na tarefa aberta.
        let da_tarefa = bot.tarefa_ativa.as_deref().map(|tarefa_id| {
            let tarefa = sessao.quadro.tarefa(tarefa_id);
            let titulo = tarefa.map(|tarefa| tarefa.titulo.as_str());
            let revisando = tarefa.is_some_and(|tarefa| tarefa.coluna == ColunaDaTarefa::Revisao);
            let espera = sessao.aprovacoes.tarefa_tem_pendente(tarefa_id);
            div()
                .w_full()
                .min_w_0()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(if espera { tema::estado_de_aviso() } else { tema::divisoria() })
                .debug_selector(|| "tarefa-do-bot".into())
                .child(div().flex_1().min_w_0().whitespace_normal().child(frase_da_tarefa_do_bot_em(titulo, espera, revisando)))
                .child(
                    botao("abrir-tarefa-do-bot", "Abrir a tarefa", espera)
                        .flex_none()
                        .debug_selector(|| "abrir-tarefa-do-bot".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.abrir_tarefa_do_bot(cx))),
                )
        });
        // O servidor entrega a conversa em páginas: as mensagens mais antigas vêm a pedido.
        let anteriores = sessao.conversa.tem_mais.then(|| {
            div().w_full().flex_none().flex().justify_center().child(
                botao(
                    "carregar-anteriores",
                    if sessao.carregando_anteriores { "Carregando…" } else { "Carregar mensagens anteriores" },
                    false,
                )
                .debug_selector(|| "carregar-anteriores".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.carregar_anteriores(cx))),
            )
        });
        // Quem lê mais acima volta ao fim por aqui; o rótulo diz se chegou algo enquanto isso.
        let descer = (!descendo && !no_fim(&sessao.leitura.rolagem)).then(|| {
            let rotulo = if sessao.leitura.novidade_abaixo { "Novas mensagens" } else { "Ir para o fim" };
            div().absolute().bottom_3().right_6().child(
                botao("descer", rotulo, sessao.leitura.novidade_abaixo)
                    .debug_selector(|| "descer".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.descer(cx))),
            )
        });
        // A busca dos pendentes falhou e tenta de novo sozinha; enquanto isso, a pessoa sabe e pode pedir já.
        let sem_pedidos = (sessao.carga_de_aprovacoes == Carga::Falhou).then(|| {
            div()
                .px_4()
                .pb_2()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .child(
                    div()
                        .text_color(tema::estado_de_aviso())
                        .debug_selector(|| "pedidos-sem-conferir".into())
                        .child("Não foi possível buscar os pedidos de aprovação. Pode haver um pedido esperando por você."),
                )
                .child(
                    botao("buscar-pedidos", "Buscar pedidos de novo", false)
                        .debug_selector(|| "buscar-pedidos".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_pedidos_agora(cx))),
                )
        });
        let sugestao = sessao.destino_sugerido(cx);
        let acao = if respondendo(bot, &sessao.conversa) {
            botao("parar", if sessao.parando { "Parando…" } else { "Parar" }, false)
                .debug_selector(|| "parar".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.parar(cx)))
        } else if let Some(destino) = sugestao {
            botao("sugerir-delegacao", format!("Delegar · {}", destino.titulo), true)
                .debug_selector(|| "sugerir-delegacao".into())
                .on_click(cx.listener(move |janela, _, _, cx| janela.mostrar_equipes(destino, cx)))
        } else {
            botao("enviar", "Enviar", true)
                .debug_selector(|| "enviar".into())
                .gap_1p5()
                .child(desenho::icone(Icone::Enviar, tema::texto_no_destaque(), 14.))
                .on_click(cx.listener(|janela, _, _, cx| janela.enviar(cx)))
        };
        let faixa = tema::superficie_do_bot(cor_do_bot);
        let gradiente = gpui::linear_gradient(90., gpui::linear_color_stop(faixa, 0.), gpui::linear_color_stop(tema::painel(), 1.));
        let mut identificacao = motor_e_modelo(sessao.catalogo.as_ref(), bot);
        if let Some(p) = &bot.especialidade {
            identificacao = format!("{} · {identificacao}", p.titulo);
        }
        let foco = sessao.compositor.focus_handle(cx).is_focused(window);

        // Sem largura mínima zero, um texto longo empurra a coluna para fora da janela em vez de quebrar.
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(gradiente)
                    .border_b_1()
                    .border_color(cor_do_bot.opacity(0.18))
                    .child(com_emblema(bot, figura, 20.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(20.))
                                    .line_height(px(26.))
                                    .text_color(tema::texto_forte())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(bot.nome.clone()),
                            )
                            .child(
                                div()
                                    .id("motor-da-conversa")
                                    .debug_selector(|| "motor-da-conversa".into())
                                    .truncate()
                                    .text_color(tema::legenda(faixa))
                                    .child(identificacao.clone())
                                    .tooltip(dica(identificacao)),
                            )
                            .when_some(
                                awikabot_cliente::google::resumo_dos_servicos_do_bot(bot.servicos_google.as_deref()),
                                |cabecalho, servicos| {
                                    cabecalho.child(
                                        texto_pequeno(servicos.clone(), tema::legenda(faixa))
                                            .id("bot-servicos-google")
                                            .debug_selector(|| "bot-servicos-google".into())
                                            .truncate()
                                            .tooltip(dica(servicos)),
                                    )
                                },
                            )
                            .when_some(situacao, |cabecalho, estado| {
                                cabecalho.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(indicador(estado, cor_do_bot))
                                        .child(texto_pequeno(estado.rotulo(), tema::texto_forte()).truncate()),
                                )
                            }),
                    )
                    .child({
                        let pendentes = sessao.aprovacoes_google.len();
                        let rotulo = if pendentes == 0 { "Google".to_owned() } else { format!("Google ({pendentes})") };
                        botao("abrir-integracoes-google", rotulo, pendentes > 0)
                            .flex_none()
                            .debug_selector(|| "abrir-integracoes-google".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_google(cx)))
                    })
                    .child({
                        let pediu = sessao.conversa.mensagens.last().is_some_and(|m| {
                            m.papel == MensagemPapel::Bot && m.estado == MensagemEstado::Completa && m.texto.trim() == "[expo:status]"
                        });
                        botao("abrir-cofre", if pediu { "Consultar Expo" } else { "Cofre" }, pediu)
                            .gap_2()
                            .flex_none()
                            .when(!pediu && window.viewport_size().width >= px(800.), |b| {
                                b.child(desenho::icone(Icone::Cofre, tema::texto_secundario(), 15.))
                            })
                            .debug_selector(|| "abrir-cofre".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_expo(cx)))
                    })
                    .child(
                        botao("editar-bot", "Editar", false)
                            .gap_2()
                            .flex_none()
                            .when(window.viewport_size().width >= px(800.), |b| {
                                b.child(desenho::icone(Icone::Editar, tema::texto_secundario(), 15.))
                            })
                            .debug_selector(|| "editar-bot".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.editar_selecionado(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("mensagens")
                            .debug_selector(|| "mensagens".into())
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&sessao.leitura.rolagem)
                            .px_6()
                            .py_4()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_5()
                            .when(vazia, |lista| {
                                lista.child(
                                    div()
                                        .flex_1()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_3()
                                        .debug_selector(|| "inicio-da-conversa".into())
                                        .child(desenho::retrato(cor_do_bot, if compacta { 115. } else { 188. }, Olhar::Parado))
                                        .child(
                                            div()
                                                .text_size(px(18.))
                                                .line_height(px(24.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(tema::texto_forte())
                                                .child("O que vamos fazer hoje?"),
                                        )
                                        .child(
                                            div()
                                                .text_color(tema::texto_secundario())
                                                .child("Enter para enviar   ·   Shift + Enter para nova linha"),
                                        ),
                                )
                            })
                            // A ordem dos filhos é a que `posicao_na_conversa` conta: a linha da
                            // tarefa vem depois de todos os itens.
                            .children(anteriores)
                            .children(itens.into_iter().map(|item| item.max_w(px(800.))))
                            .children(da_tarefa),
                    )
                    .children(descer),
            )
            .children(sem_pedidos)
            .children(aviso)
            .children(recusa)
            .children(sugestao.filter(|_| sessao.escolhendo_equipe).map(|destino| Self::escolha_da_equipe(sessao, destino, cx)))
            .child(
                div()
                    .flex_none()
                    .mx_4()
                    .mb_3()
                    .mt_1()
                    .p_2()
                    .flex()
                    .items_end()
                    .gap_2()
                    .bg(tema::elevado())
                    .rounded_xl()
                    .border_1()
                    .border_color(if foco { tema::destaque() } else { tema::borda_de_controle() })
                    .child(div().flex_1().min_w_0().child(sessao.compositor.clone()))
                    .child(acao.flex_none().rounded_lg().h(px(32.))),
            )
    }
}
