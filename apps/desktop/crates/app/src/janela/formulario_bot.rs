//! O formulário de criar ou editar um bot, aberto no lugar da conversa.

mod profissao;

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::catalogo::{
    Opcao, ROTULO_OUTRO_MODELO, modelo_marcado, motores_para_criar, nome_do_motor, opcoes_de_esforco, opcoes_de_modelo,
    texto_ao_escolher_outro, trocar_motor,
};
use awikabot_cliente::contrato::{Bot, Catalogo, CorDeBot, limites};
use awikabot_cliente::cor_do_bot::{ORDEM, nome_da_cor, nome_no_contrato, posicao};
use awikabot_cliente::formulario_bot::{CamposBot, ErrosBot, OPCOES_DE_ACESSO, campos_do_bot, edicao_do_bot, validar_bot};
use gpui::{Context, Entity, Focusable, SharedString, Subscription, div, prelude::*, px};

use super::{Janela, Tela, botao, campo_do_formulario, dica, mensagem_do_erro, rotulo_do_campo, texto_pequeno};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::desenho::{self, Olhar};
use crate::tema;

/// O formulário de criar ou editar um bot, aberto no lugar da conversa.
pub(super) struct Formulario {
    /// O bot em edição; `None` quando é um bot novo.
    pub(super) bot: Option<Bot>,
    profissao: profissao::Editor,
    pub(super) nome: Entity<CampoDeTexto>,
    pub(super) modelo: Entity<CampoDeTexto>,
    pub(super) instrucoes: Entity<CampoDeTexto>,
    /// Escolhido na lista ao criar; na edição, o do bot, que não muda.
    pub(super) motor: String,
    /// Escolhido na lista; vazio é o padrão do motor.
    pub(super) esforco: String,
    /// Escolhida na linha de cores; `None` é a automática.
    pub(super) cor: Option<CorDeBot>,
    /// Escolhido na lista; vazio segue o acesso escolhido para o motor.
    pub(super) acesso: String,
    pub(super) erros: ErrosBot,
    pub(super) ocupado: bool,
    pub(super) aviso: Option<SharedString>,
    _assinaturas: Vec<Subscription>,
}

impl Janela {
    // --- Formulário de bot --------------------------------------------------------

    /// Abre o formulário no lugar da conversa: vazio para um bot novo, ou com os dados do bot.
    pub(super) fn abrir_formulario(&mut self, bot: Option<Bot>, cx: &mut Context<Self>) {
        let Tela::Sessao(_) = &self.tela else { return };
        let campos = bot.as_ref().map(campos_do_bot).unwrap_or_default();
        let nome = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Como o bot aparece na lista", limites::NOME_BOT, cx);
            campo.definir(&campos.nome, cx);
            campo
        });
        let modelo = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Padrão do motor", limites::MODELO, cx);
            campo.definir(&campos.modelo, cx);
            campo
        });
        // Nas instruções, Enter quebra a linha: o que salva é o botão, ou Enter nos outros campos.
        let instrucoes = cx.new(|cx| {
            let mut campo = CampoDeTexto::area("O que este bot precisa saber e como deve agir", limites::INSTRUCOES, (6, 14), false, cx);
            campo.definir(&campos.instrucoes, cx);
            campo
        });
        let assinaturas =
            [&nome, &modelo].map(|campo| cx.subscribe(campo, |janela: &mut Self, _, _: &Confirmado, cx| janela.salvar_bot(cx))).into();
        self.foco_pendente = Some(nome.focus_handle(cx));
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        // O formulário toma o lugar da tela "Motores" e "Integrações Google", se abertas.
        sessao.motores = None;
        sessao.google = None;
        sessao.pendencias = None;
        sessao.formulario = Some(Formulario {
            profissao: profissao::Editor::novo(cx),
            bot,
            nome,
            modelo,
            instrucoes,
            motor: campos.motor,
            esforco: campos.esforco,
            cor: campos.cor,
            acesso: campos.acesso,
            erros: ErrosBot::default(),
            ocupado: false,
            aviso: None,
            _assinaturas: assinaturas,
        });
        self.carregar_catalogo(&credencial, cx);
        self.carregar_profissoes(cx);
        cx.notify();
    }

    /// Busca o catálogo de novo a cada formulário: um servidor atualizado pode ter mudado as listas.
    pub(super) fn carregar_catalogo(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.catalogo(&do_pedido),
            move |janela, resposta, cx| match resposta {
                Ok(catalogo) => {
                    if let Some(sessao) = janela.sessao_de(&da_resposta) {
                        sessao.catalogo = Some(catalogo);
                        cx.notify();
                    }
                }
                Err(ErroApi::NaoAutenticado) => {
                    janela.conferir::<Catalogo>(&da_resposta, Err(ErroApi::NaoAutenticado), cx);
                }
                // Sem catálogo o formulário funciona: um servidor anterior à rota responde 404.
                Err(_) => {}
            },
        );
    }

    /// Um item da lista de modelos: o campo fica com o modelo dele, e "Auto" o esvazia.
    fn escolher_modelo(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.modelo.update(cx, |campo, cx| campo.definir(valor, cx));
        cx.notify();
    }

    /// "Outro": o teclado vai ao campo do modelo, que perde o modelo da lista, se era um.
    fn escolher_outro_modelo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        let opcoes = opcoes_de_modelo(sessao.catalogo.as_ref(), &formulario.motor);
        if let Some(texto) = texto_ao_escolher_outro(formulario.modelo.read(cx).texto(), &opcoes) {
            formulario.modelo.update(cx, |campo, cx| campo.definir(&texto, cx));
        }
        self.foco_pendente = Some(formulario.modelo.focus_handle(cx));
        cx.notify();
    }

    /// Só ao criar: o motor de um bot não muda.
    fn escolher_motor(&mut self, motor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        if formulario.bot.is_some() {
            return;
        }
        let atuais = CamposBot {
            modelo: formulario.modelo.read(cx).texto().to_owned(),
            motor: formulario.motor.clone(),
            esforco: formulario.esforco.clone(),
            ..CamposBot::default()
        };
        let trocados = trocar_motor(sessao.catalogo.as_ref(), &atuais, motor);
        if trocados.modelo != atuais.modelo {
            formulario.modelo.update(cx, |campo, cx| campo.definir(&trocados.modelo, cx));
        }
        formulario.motor = trocados.motor;
        formulario.esforco = trocados.esforco;
        cx.notify();
    }

    fn escolher_esforco(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.esforco = valor.to_owned();
        cx.notify();
    }

    /// `None` é a cor automática.
    fn escolher_cor(&mut self, cor: Option<CorDeBot>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.cor = cor;
        cx.notify();
    }

    /// Vale para qualquer motor, ao criar e ao editar: quem diz se a chave existe é o servidor, ao salvar.
    fn escolher_acesso_do_bot(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        formulario.acesso = valor.to_owned();
        cx.notify();
    }

    pub(super) fn editar_selecionado(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let bot = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id)).cloned();
        if bot.is_some() {
            self.abrir_formulario(bot, cx);
        }
    }

    pub(super) fn fechar_formulario(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.formulario.take().is_some() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    fn salvar_bot(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(formulario) = &mut sessao.formulario else { return };
        if formulario.ocupado {
            return;
        }
        let campos = CamposBot {
            nome: formulario.nome.read(cx).texto().to_owned(),
            instrucoes: formulario.instrucoes.read(cx).texto().to_owned(),
            modelo: formulario.modelo.read(cx).texto().to_owned(),
            motor: formulario.motor.clone(),
            esforco: formulario.esforco.clone(),
            cor: formulario.cor,
            acesso: formulario.acesso.clone(),
        };
        formulario.aviso = None;
        let mut entrada = match validar_bot(&campos) {
            Ok(entrada) => entrada,
            Err(erros) => {
                // O teclado vai para o primeiro campo a corrigir.
                let a_corrigir = if erros.nome.is_some() {
                    &formulario.nome
                } else if erros.modelo.is_some() {
                    &formulario.modelo
                } else {
                    &formulario.instrucoes
                };
                self.foco_pendente = Some(a_corrigir.focus_handle(cx));
                formulario.erros = erros;
                cx.notify();
                return;
            }
        };
        match formulario.profissao.alteracao(cx) {
            Ok(perfil) => entrada.perfil = perfil,
            Err(aviso) => {
                formulario.aviso = Some(aviso.into());
                cx.notify();
                return;
            }
        }
        formulario.erros = ErrosBot::default();
        let credencial = sessao.credencial.clone();
        let (do_pedido, da_resposta) = (credencial.clone(), credencial);
        let depois = move |janela: &mut Self, resposta: Result<Bot, ErroApi>, cx: &mut Context<Self>| {
            janela.ao_salvar_bot(&da_resposta, resposta, cx)
        };
        match &formulario.bot {
            None => {
                formulario.ocupado = true;
                self.em_segundo_plano(cx, move |api| api.criar_bot(&do_pedido, &entrada), depois);
            }
            Some(bot) => match edicao_do_bot(bot, &entrada) {
                // Nada mudou: salvar é só fechar.
                None => self.fechar_formulario(cx),
                Some(edicao) => {
                    formulario.ocupado = true;
                    let bot_id = bot.id.clone();
                    self.em_segundo_plano(cx, move |api| api.editar_bot(&do_pedido, &bot_id, &edicao), depois);
                }
            },
        }
        cx.notify();
    }

    fn ao_salvar_bot(&mut self, credencial: &Credencial, resposta: Result<Bot, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        match resposta {
            Ok(bot) => {
                let id = bot.id.clone();
                sessao.bots.guardar(bot);
                self.fechar_formulario(cx);
                self.selecionar(credencial, id, cx);
            }
            // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<Bot>(credencial, Err(ErroApi::NaoAutenticado), cx);
            }
            // Os outros erros ficam no formulário, com o que a pessoa digitou.
            Err(erro) => {
                if let Some(formulario) = &mut sessao.formulario {
                    formulario.ocupado = false;
                    formulario.aviso = Some(mensagem_do_erro(&erro));
                }
                cx.notify();
            }
        }
    }

    /// Uma lista de escolha única, em botões: o marcado tem a cor de destaque. Cada item tem o nome de
    /// teste `{lista}-{valor}`, com `vazio` no lugar do valor vazio ("Auto", "Padrão" e "Padrão do motor").
    fn lista_do_formulario(
        &self,
        lista: &'static str,
        opcoes: Vec<Opcao>,
        marcado: Option<&str>,
        escolher: fn(&mut Self, &str, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div().flex().flex_wrap().gap_2().children(opcoes.into_iter().enumerate().map(|(indice, opcao)| {
            let seletor = format!("{lista}-{}", if opcao.valor.is_empty() { "vazio" } else { opcao.valor.as_str() });
            let principal = marcado == Some(opcao.valor.as_str());
            let valor = opcao.valor;
            botao((lista, indice), opcao.rotulo, principal)
                .debug_selector(move || seletor)
                .on_click(cx.listener(move |janela, _, _, cx| escolher(janela, &valor, cx)))
        }))
    }

    pub(super) fn desenhar_formulario(&self, formulario: &Formulario, catalogo: Option<&Catalogo>, cx: &mut Context<Self>) -> gpui::Div {
        let texto_do_modelo = formulario.modelo.read(cx).texto().to_owned();
        let opcoes_do_modelo = opcoes_de_modelo(catalogo, &formulario.motor);
        let marcado = modelo_marcado(&texto_do_modelo, &opcoes_do_modelo).map(str::to_owned);
        let lista_de_modelos = self.lista_do_formulario("modelo", opcoes_do_modelo, marcado.as_deref(), Self::escolher_modelo, cx).child(
            botao("modelo-outro", ROTULO_OUTRO_MODELO, marcado.is_none())
                .debug_selector(|| "modelo-outro".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.escolher_outro_modelo(cx))),
        );
        let escolha_do_motor = match &formulario.bot {
            None => {
                self.lista_do_formulario("motor", motores_para_criar(catalogo), Some(formulario.motor.as_str()), Self::escolher_motor, cx)
            }
            Some(_) => div()
                .text_color(tema::texto_forte())
                .debug_selector(|| "motor-do-bot".into())
                .child(nome_do_motor(catalogo, &formulario.motor)),
        };
        let motor = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Motor"))
            .child(escolha_do_motor)
            .child(texto_pequeno("Escolhido na criação: a conversa fica guardada no motor, e ele não muda.", tema::texto_apagado()))
            .children(formulario.erros.motor.clone().map(|erro| texto_pequeno(erro, tema::estado_de_erro())));
        let opcoes_do_esforco = opcoes_de_esforco(catalogo, &formulario.motor, &formulario.esforco);
        let esforco = (opcoes_do_esforco.len() > 1).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(rotulo_do_campo("Esforço"))
                .child(self.lista_do_formulario(
                    "esforco",
                    opcoes_do_esforco,
                    Some(formulario.esforco.as_str()),
                    Self::escolher_esforco,
                    cx,
                ))
                .child(texto_pequeno("Quanto o modelo pensa antes de responder. Padrão deixa o motor decidir.", tema::texto_apagado()))
                .children(formulario.erros.esforco.clone().map(|erro| texto_pequeno(erro, tema::estado_de_erro())))
        });
        // "Automática" e um mascote de cada cor. Os nomes de teste são `cor-automatica` e
        // `cor-{nome no contrato}`.
        let automatica = botao("cor-automatica", "Automática", formulario.cor.is_none())
            .debug_selector(|| "cor-automatica".into())
            .on_click(cx.listener(|janela, _, _, cx| janela.escolher_cor(None, cx)));
        let amostras = ORDEM.into_iter().map(|cor| {
            let seletor = format!("cor-{}", nome_no_contrato(cor));
            let marcada = formulario.cor == Some(cor);
            div()
                .id(("cor", posicao(cor)))
                .flex_none()
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .border_2()
                .border_color(if marcada { tema::destaque() } else { tema::borda_de_controle() })
                .bg(if marcada { tema::selecionado() } else { tema::elevado() })
                .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
                .child(desenho::avatar(tema::cor_de_bot(posicao(cor)), 18., Olhar::Parado))
                .tooltip(dica(nome_da_cor(cor)))
                .debug_selector(move || seletor)
                .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_cor(Some(cor), cx)))
        });
        let cor = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Cor"))
            .child(div().flex().flex_wrap().items_center().gap_2().child(automatica).children(amostras))
            .child(texto_pequeno(
                match formulario.cor {
                    Some(escolhida) => format!("{}. Aparece igual em todo computador.", nome_da_cor(escolhida)),
                    None => "Automática: o app escolhe uma cor para o bot, e ela não muda.".to_owned(),
                },
                tema::texto_apagado(),
            ));
        let opcoes_do_acesso =
            OPCOES_DE_ACESSO.iter().map(|(valor, rotulo)| Opcao { valor: (*valor).to_owned(), rotulo: (*rotulo).to_owned() }).collect();
        let acesso = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(rotulo_do_campo("Acesso"))
            .child(self.lista_do_formulario(
                "acesso",
                opcoes_do_acesso,
                Some(formulario.acesso.as_str()),
                Self::escolher_acesso_do_bot,
                cx,
            ))
            .child(texto_pequeno(
                "Como este bot paga pelo uso do motor. Padrão do motor segue o acesso escolhido para o motor; a chave de API é a guardada para ele.",
                tema::texto_apagado(),
            ))
            .children(formulario.erros.acesso.clone().map(|erro| texto_pequeno(erro, tema::estado_de_erro())));
        let titulo: SharedString = match &formulario.bot {
            Some(bot) => format!("Editar {}", bot.nome).into(),
            None => "Novo bot".into(),
        };
        let aviso = formulario.aviso.clone().map(|texto| div().text_color(tema::estado_de_erro()).child(texto));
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
                div().id("formulario-de-bot").flex_1().min_h_0().overflow_y_scroll().p_4().child(
                    div()
                        .w_full()
                        .max_w(px(560.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(campo_do_formulario("Nome", &formulario.nome, None, formulario.erros.nome.as_ref()))
                        .child(self.desenhar_profissao(formulario, cx))
                        .child(motor)
                        .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Modelo")).child(lista_de_modelos))
                        .child(campo_do_formulario(
                            "Nome do modelo",
                            &formulario.modelo,
                            Some("Auto, ou o campo em branco, usa o modelo padrão do motor. Para um modelo fora da lista, digite aqui."),
                            formulario.erros.modelo.as_ref(),
                        ))
                        .children(esforco)
                        .child(cor)
                        .child(acesso)
                        .child(campo_do_formulario(
                            "Instruções",
                            &formulario.instrucoes,
                            Some("Enter quebra a linha. Para salvar, use o botão, ou Enter no nome ou no modelo."),
                            formulario.erros.instrucoes.as_ref(),
                        )),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(tema::divisoria())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(aviso)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                botao("salvar-bot", if formulario.ocupado { "Salvando…" } else { "Salvar" }, true)
                                    .debug_selector(|| "salvar-bot".into())
                                    .on_click(cx.listener(|janela, _, _, cx| janela.salvar_bot(cx))),
                            )
                            .child(
                                botao("cancelar-bot", "Cancelar", false)
                                    .debug_selector(|| "cancelar-bot".into())
                                    .on_click(cx.listener(|janela, _, _, cx| janela.fechar_formulario(cx))),
                            ),
                    ),
            )
    }
}
