//! Cartão nativo do Expo. Nenhuma mensagem dispara uma chamada ou preenche um campo.
use awikabot_cliente::expo::{Cartao, Erro, Estado, PRAZO, Permissao};
use gpui::{Context, Entity, Focusable, Task, div, prelude::*, px};

use super::{CampoDeTexto, Janela, PedidoTurno, SessaoAberta, Tela, botao, campo_do_formulario, ir_ao_fim, tema, texto_pequeno};

pub(super) struct Painel {
    bot: String,
    nome: String,
    projeto: Entity<CampoDeTexto>,
    token: Entity<CampoDeTexto>,
    cartao: Cartao,
    aviso: Option<&'static str>,
    consultando: bool,
    tentativa: u64,
    expirado: bool,
    resultado: Option<Estado>,
    _prazo: Task<()>,
}

impl Painel {
    pub(super) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        if !self.expirado && self.cartao.projeto().is_none() { vec![&self.projeto, &self.token] } else { vec![] }
    }
    fn limpar(&self, cx: &mut Context<Janela>) {
        self.token.update(cx, |campo, cx| campo.definir("", cx));
        self.projeto.update(cx, |campo, cx| campo.definir("", cx));
    }
}

fn registrar(historico: &mut Vec<String>, painel: &Painel, texto: &str) {
    historico.insert(0, format!("{} · {texto}", painel.nome));
    historico.truncate(5);
}

impl Janela {
    pub(super) fn abrir_expo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        if s.com_algo_por_cima() {
            return;
        }
        let Some(bot) = s.bots.iter().find(|b| Some(&b.id) == s.selecionado.as_ref()) else { return };
        let cartao = match Cartao::abrir(self.cofre.as_ref(), &s.credencial, &bot.id) {
            Ok(c) => c,
            Err(e) => {
                s.aviso = Some(e.aviso().into());
                cx.notify();
                return;
            }
        };
        let projeto = cx.new(|cx| CampoDeTexto::new("ID do projeto EAS", 100, cx));
        let token = cx.new(|cx| CampoDeTexto::mascarado("Token de acesso limitado", 1024, cx));
        self.foco_pendente = Some(if cartao.projeto().is_none() { projeto.focus_handle(cx) } else { self.foco.clone() });
        s.abertura_expo += 1;
        let abertura = s.abertura_expo;
        let dono = s.credencial.clone();
        let prazo = cx.spawn(async move |janela, cx| {
            cx.background_executor().timer(PRAZO).await;
            let _ = janela.update(cx, |j, cx| {
                if let Some(s) = j.sessao_de(&dono)
                    && s.abertura_expo == abertura
                    && let Some(p) = &mut s.expo
                {
                    // Não devolver o foco ao chat quando a pessoa pode estar prestes a colar o token.
                    p.limpar(cx);
                    p.resultado = None;
                    p.consultando = false;
                    p.expirado = true;
                    j.foco_pendente = Some(j.foco.clone());
                    cx.notify();
                }
            });
        });
        s.aviso = None;
        s.expo = Some(Box::new(Painel {
            bot: bot.id.clone(),
            nome: bot.nome.clone(),
            projeto,
            token,
            cartao,
            aviso: None,
            consultando: false,
            tentativa: 0,
            expirado: false,
            resultado: None,
            _prazo: prazo,
        }));
        cx.notify();
    }

    pub(super) fn fechar_expo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        if let Some(p) = s.expo.take() {
            p.limpar(cx);
            self.foco_pendente = Some(s.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    fn salvar_expo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        let Some(p) = s.expo.as_mut() else { return };
        let resultado = p.cartao.conectar(self.cofre.as_ref(), p.projeto.read(cx).texto().trim(), p.token.read(cx).texto().trim());
        p.token.update(cx, |campo, cx| campo.definir("", cx));
        match resultado {
            Ok(()) => {
                p.limpar(cx);
                p.aviso = None;
                self.foco_pendente = Some(self.foco.clone());
                registrar(&mut s.historico_expo, p, "Conexão guardada sem permissão de uso");
            }
            Err(e) => p.aviso = Some(e.aviso()),
        }
        cx.notify();
    }

    fn desconectar_expo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        let Some(p) = s.expo.as_mut() else { return };
        p.consultando = false;
        p.resultado = None;
        match p.cartao.desconectar(self.cofre.as_ref()) {
            Ok(()) => {
                registrar(&mut s.historico_expo, p, "Conexão removida deste computador");
                p.aviso = Some("Acesso local removido. Para invalidar o token no Expo, revogue-o também lá.");
                self.foco_pendente = Some(p.projeto.focus_handle(cx));
            }
            Err(e) => p.aviso = Some(e.aviso()),
        }
        cx.notify();
    }

    fn consultar_expo(&mut self, modo: Permissao, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        let Some(p) = s.expo.as_mut() else { return };
        if p.consultando || p.resultado.is_some() || !s.bots.iter().any(|b| b.id == p.bot && b.nome == p.nome) {
            return;
        }
        let Some(bot) = s.selecionado.as_deref() else { return };
        let op = match p.cartao.autorizar(self.cofre.as_ref(), bot, modo) {
            Ok(op) => op,
            Err(e) => {
                p.aviso = Some(e.aviso());
                cx.notify();
                return;
            }
        };
        p.aviso = None;
        p.consultando = true;
        p.tentativa += 1;
        let tentativa = p.tentativa;
        registrar(
            &mut s.historico_expo,
            p,
            match modo {
                Permissao::UmaVez => "Uma consulta autorizada",
                Permissao::AteRevogar => "Consultas permitidas até revogar",
                Permissao::Repetir => "Nova consulta",
            },
        );
        let dono = s.credencial.clone();
        let abertura = s.abertura_expo;
        let cofre = self.cofre.clone();
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |_| {
                #[cfg(not(test))]
                {
                    op.executar(cofre.as_ref())
                }
                // A janela de teste nunca sai para a internet. O transporte é provado no cliente.
                #[cfg(test)]
                {
                    op.executar_simulada(cofre.as_ref())
                }
            },
            move |j, resposta, cx| {
                let Some(s) = j.sessao_de(&dono) else { return };
                if abertura != s.abertura_expo {
                    return;
                }
                let Some(p) = s.expo.as_mut() else { return };
                if !p.consultando || p.tentativa != tentativa || p.cartao.expirou() {
                    return;
                }
                p.consultando = false;
                match resposta {
                    Ok(estado) => {
                        p.resultado = Some(estado);
                        registrar(&mut s.historico_expo, p, estado.mensagem())
                    }
                    Err(e) => {
                        p.aviso = Some(e.aviso());
                        registrar(&mut s.historico_expo, p, "Consulta sem resultado")
                    }
                }
                cx.notify();
            },
        );
    }

    fn enviar_expo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        let Some(p) = s.expo.as_mut() else { return };
        if p.cartao.expirou()
            || s.selecionado.as_ref() != Some(&p.bot)
            || s.rascunhos.enviando(&p.bot)
            || !s.bots.iter().any(|b| b.id == p.bot && b.nome == p.nome && !b.turno_ativo)
        {
            p.aviso = Some("Confira se o bot continua disponível e aguarde o fim da resposta.");
            cx.notify();
            return;
        }
        let Some(estado) = p.resultado.take() else { return };
        let pedido = PedidoTurno { texto: estado.mensagem().to_owned() };
        let (dono, bot) = (s.credencial.clone(), p.bot.clone());
        let (destino, id) = (dono.clone(), bot.clone());
        self.fechar_expo(cx);
        self.em_segundo_plano(
            cx,
            move |api| api.enviar_turno(&destino, &id, &pedido),
            move |j, resposta, cx| {
                let Some(turno) = j.conferir(&dono, resposta, cx) else { return };
                let Some(s) = j.sessao_de(&dono) else { return };
                if !s.terminados.ja_terminou(&turno.bot) {
                    s.bots.marcar_turno(&bot, true)
                }
                if s.selecionado.as_ref() == Some(&bot) {
                    s.conversa.registrar_turno(turno);
                    ir_ao_fim(&mut s.leitura);
                }
                cx.notify();
            },
        );
    }

    pub(super) fn desenhar_expo(&self, s: &SessaoAberta, p: &Painel, cx: &mut Context<Self>) -> gpui::Div {
        let titulo = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().font_weight(gpui::FontWeight::SEMIBOLD).text_color(tema::texto_forte()).child("Cofre de integrações"))
            .child(
                botao("fechar-cofre", "Fechar", false)
                    .debug_selector(|| "fechar-cofre".into())
                    .on_click(cx.listener(|j, _, _, cx| j.fechar_expo(cx))),
            );
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded_lg()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::divisoria())
            .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Expo / EAS  ·  Última compilação"))
            .child(div().truncate().child(format!("{}  ·  {}", p.nome, p.bot)))
            .child(texto_pequeno(
                "Somente leitura. O cartão fecha em 2 minutos. O token permanece no cofre deste computador.",
                tema::texto_secundario(),
            ));
        if p.expirado {
            card = card.child(texto_pequeno(Erro::Expirou.aviso(), tema::estado_de_aviso()).debug_selector(|| "expo-expirado".into()));
        } else if let Some(projeto) = p.cartao.projeto() {
            card = card
                .child(div().child(format!("Projeto  ·  {projeto}")))
                .child(texto_pequeno(format!("Consultas autorizadas nesta conexão  ·  {}", p.cartao.usos()), tema::texto_secundario()));
            if let Some(id) = p.cartao.autorizado() {
                let nome = s.bots.iter().find(|b| b.id == id).map_or(id, |b| b.nome.as_str());
                card = card.child(div().child(format!("Até revogar  ·  {nome}")));
            }
            if p.consultando {
                card = card.child(div().child("Consultando o Expo…"));
            } else if let Some(estado) = p.resultado {
                card = card
                    .child(div().text_color(tema::texto_forte()).child(estado.mensagem()))
                    .child(texto_pequeno("Enviar inicia um turno com apenas o estado acima.", tema::texto_secundario()))
                    .child(
                        botao("expo-enviar", "Enviar estado ao bot", true)
                            .debug_selector(|| "expo-enviar".into())
                            .on_click(cx.listener(|j, _, _, cx| j.enviar_expo(cx))),
                    );
            } else if p.aviso.is_none() {
                if p.cartao.recorrente() {
                    card = card.child(
                        botao("expo-repetir", "Consultar novamente", true)
                            .debug_selector(|| "expo-repetir".into())
                            .on_click(cx.listener(|j, _, _, cx| j.consultar_expo(Permissao::Repetir, cx))),
                    );
                } else if p.cartao.autorizado().is_none() {
                    card = card
                        .child(texto_pequeno(
                            "Cada consulta exige um clique. Outros bots não herdam a permissão.",
                            tema::texto_secundario(),
                        ))
                        .child(
                            botao("expo-uma", "Consultar uma vez", true)
                                .debug_selector(|| "expo-uma".into())
                                .on_click(cx.listener(|j, _, _, cx| j.consultar_expo(Permissao::UmaVez, cx))),
                        )
                        .child(
                            botao("expo-sempre", "Consultar e permitir até revogar", false)
                                .debug_selector(|| "expo-sempre".into())
                                .on_click(cx.listener(|j, _, _, cx| j.consultar_expo(Permissao::AteRevogar, cx))),
                        );
                } else {
                    card = card.child(div().child("Esta conexão está reservada a outro bot."));
                }
            }
            card = card.child(
                botao("expo-revogar", "Revogar e remover conexão local", false)
                    .debug_selector(|| "expo-revogar".into())
                    .on_click(cx.listener(|j, _, _, cx| j.desconectar_expo(cx))),
            );
        } else {
            card = card
                .child(campo_do_formulario("ID do projeto EAS", &p.projeto, Some("Use o valor de extra.eas.projectId."), None))
                .child(campo_do_formulario(
                    "Token de acesso do Expo",
                    &p.token,
                    Some("Use um token limitado. Nunca envie a credencial pelo chat."),
                    None,
                ))
                .child(
                    botao("expo-guardar", "Guardar neste computador", true)
                        .debug_selector(|| "expo-guardar".into())
                        .on_click(cx.listener(|j, _, _, cx| j.salvar_expo(cx))),
                );
        }
        let painel = div()
            .w_full()
            .max_w(px(610.))
            .flex()
            .flex_col()
            .gap_3()
            .child(titulo)
            .child(card.children(p.aviso.map(|a| texto_pequeno(a, tema::estado_de_aviso()))))
            .when(!s.historico_expo.is_empty(), |d| {
                d.child(div().child("Atividade nesta sessão"))
                    .children(s.historico_expo.iter().map(|linha| texto_pequeno(linha.clone(), tema::texto_secundario())))
            });
        div()
            .size_full()
            .child(div().id("cofre-expo").size_full().overflow_y_scroll().p_4().child(div().flex().justify_center().child(painel)))
    }
}
