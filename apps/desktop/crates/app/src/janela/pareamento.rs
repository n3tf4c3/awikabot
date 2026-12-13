//! A tela de pareamento e o fluxo de parear e desparear este computador.

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::contrato::{PedidoPareamento, RespostaPareamento, VERSAO_PROTOCOLO, limites};
use awikabot_cliente::despareamento::Despareamento;
use awikabot_cliente::endereco::normalizar_endereco;
use awikabot_cliente::sessao::{self, Sessao};
use gpui::{Context, Entity, SharedString, Subscription, div, prelude::*, px};

use super::{
    Janela, LIMITE_DO_CODIGO, LIMITE_DO_ENDERECO, NOME_DO_APP, Tela, botao, mensagem_do_erro, nome_padrao_do_aparelho, rotulo_do_campo,
    texto_pequeno,
};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

pub(super) struct Pareamento {
    pub(super) servidor: Entity<CampoDeTexto>,
    pub(super) codigo: Entity<CampoDeTexto>,
    pub(super) nome: Entity<CampoDeTexto>,
    pub(super) ocupado: bool,
    pub(super) aviso: Option<SharedString>,
    /// O "Desparear" que trouxe a pessoa até aqui, enquanto não terminou ou se algo dele falhou.
    pub(super) despareamento: Option<Box<Despareamento>>,
    _assinaturas: Vec<Subscription>,
}

impl Janela {
    pub(super) fn tela_de_pareamento(aviso: Option<SharedString>, cx: &mut Context<Self>) -> Pareamento {
        let servidor = cx.new(|cx| CampoDeTexto::new("https://bots.exemplo.com", LIMITE_DO_ENDERECO, cx));
        let codigo = cx.new(|cx| CampoDeTexto::new("XXXX-XXXX-XXXX", LIMITE_DO_CODIGO, cx));
        let nome = cx.new(|cx| {
            let mut campo = CampoDeTexto::new("Nome deste computador", limites::NOME_DISPOSITIVO, cx);
            campo.definir(&nome_padrao_do_aparelho(), cx);
            campo
        });
        let assinaturas = [&servidor, &codigo, &nome]
            .map(|campo| cx.subscribe(campo, |janela: &mut Self, _, _: &Confirmado, cx| janela.parear(cx)))
            .into();
        Pareamento { servidor, codigo, nome, ocupado: false, aviso, despareamento: None, _assinaturas: assinaturas }
    }

    // --- Pareamento -------------------------------------------------------------

    pub(super) fn parear(&mut self, cx: &mut Context<Self>) {
        let Tela::Pareamento(tela) = &mut self.tela else { return };
        if tela.ocupado {
            return;
        }
        let servidor = match normalizar_endereco(tela.servidor.read(cx).texto()) {
            Ok(servidor) => servidor,
            Err(motivo) => {
                tela.aviso = Some(motivo.mensagem().into());
                cx.notify();
                return;
            }
        };
        let pedido =
            PedidoPareamento { codigo: tela.codigo.read(cx).texto().to_owned(), nome: tela.nome.read(cx).texto().trim().to_owned() };
        if pedido.codigo.trim().is_empty() || pedido.nome.is_empty() {
            tela.aviso = Some("Informe o código de pareamento e o nome deste computador.".into());
            cx.notify();
            return;
        }
        tela.ocupado = true;
        tela.aviso = None;
        cx.notify();

        let destino = servidor.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.parear(&destino, &pedido),
            move |janela, resposta, cx| janela.ao_parear(servidor, resposta, cx),
        );
    }

    fn ao_parear(&mut self, servidor: String, resposta: Result<RespostaPareamento, ErroApi>, cx: &mut Context<Self>) {
        let Tela::Pareamento(tela) = &mut self.tela else { return };
        tela.ocupado = false;
        match resposta {
            Ok(resposta) if resposta.servidor.protocolo == VERSAO_PROTOCOLO => {
                let nova = Sessao { servidor, token: resposta.token, dispositivo: resposta.dispositivo };
                // A sessão só passa a valer depois de guardada.
                match sessao::guardar(self.cofre.as_ref(), &nova) {
                    Ok(()) => self.entrar(nova.credencial(), nova.dispositivo.id.clone(), cx),
                    Err(_) => {
                        tela.aviso = Some("Não foi possível guardar o pareamento neste computador. Tente de novo.".into());
                        // O token que não vai ser usado é revogado, para não ficar um aparelho fantasma no servidor.
                        let sem_uso = nova.credencial();
                        self.em_segundo_plano(cx, move |api| api.revogar_dispositivo(&sem_uso), |_, _, _| {});
                    }
                }
            }
            Ok(resposta) => {
                tela.aviso = Some(
                    format!(
                        "Este app e o servidor falam versões diferentes do protocolo (app: {VERSAO_PROTOCOLO}, servidor: {}). Atualize o mais antigo.",
                        resposta.servidor.protocolo
                    )
                    .into(),
                );
                // O token que não vai ser usado é revogado, para não ficar um aparelho fantasma no servidor.
                let sem_uso = Credencial { servidor, token: resposta.token };
                self.em_segundo_plano(cx, move |api| api.revogar_dispositivo(&sem_uso), |_, _, _| {});
            }
            Err(erro) => tela.aviso = Some(mensagem_do_erro(&erro)),
        }
        cx.notify();
    }

    pub(super) fn desparear(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        // A sessão local acaba de qualquer jeito, com o cofre esvaziado antes de qualquer outra
        // coisa. O que não der certo, no cofre ou no servidor, fica dito na tela de pareamento.
        let (despareamento, tentativa) = Despareamento::comecar(credencial.clone(), self.cofre.as_ref());
        self.ir_ao_pareamento(None, Some(despareamento), cx);
        self.revogar_despareado(credencial, tentativa, cx);
    }

    fn revogar_despareado(&mut self, credencial: Credencial, tentativa: u32, cx: &mut Context<Self>) {
        let da_resposta = credencial.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.revogar_dispositivo(&credencial),
            move |janela, resposta, cx| {
                // Vale só para o despareamento desta credencial, se a tela ainda for a dele.
                let Tela::Pareamento(tela) = &mut janela.tela else { return };
                let Some(despareamento) = tela.despareamento.as_mut().filter(|em_curso| em_curso.credencial() == &da_resposta) else {
                    return;
                };
                despareamento.ao_revogar(tentativa, &resposta);
                if despareamento.concluido() {
                    tela.despareamento = None;
                }
                cx.notify();
            },
        );
    }

    /// Repete o que falhou no despareamento: apagar o cofre, avisar o servidor, ou os dois.
    fn tentar_desparear_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Pareamento(tela) = &mut self.tela else { return };
        let Some(despareamento) = tela.despareamento.as_mut() else { return };
        let nova_tentativa = despareamento.tentar_de_novo(self.cofre.as_ref());
        let credencial = despareamento.credencial().clone();
        if despareamento.concluido() {
            tela.despareamento = None;
        }
        if let Some(tentativa) = nova_tentativa {
            self.revogar_despareado(credencial, tentativa, cx);
        }
        cx.notify();
    }

    pub(super) fn desenhar_pareamento(&self, tela: &Pareamento, cx: &mut Context<Self>) -> gpui::Div {
        let aviso = tela.aviso.clone().map(|texto| div().text_color(tema::estado_de_erro()).child(texto));
        // O que ficou por fazer do "Desparear": o acesso deste computador pode continuar valendo.
        let despareamento = tela.despareamento.as_ref().and_then(|despareamento| {
            let texto = despareamento.aviso()?;
            Some(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(div().text_color(tema::estado_de_erro()).debug_selector(|| "aviso-de-despareamento".into()).child(texto))
                    .when(despareamento.pode_tentar_de_novo(), |bloco| {
                        bloco.child(
                            botao("tentar-desparear", "Tentar de novo", false)
                                .debug_selector(|| "tentar-desparear".into())
                                .on_click(cx.listener(|janela, _, _, cx| janela.tentar_desparear_de_novo(cx))),
                        )
                    }),
            )
        });
        div().size_full().flex().items_center().justify_center().child(
            div()
                .w(px(380.))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div().flex().items_center().gap_3().child(crate::desenho::orquestrador(58.)).child(
                        div().text_size(px(26.)).text_color(tema::texto_forte()).font_weight(gpui::FontWeight::BOLD).child(NOME_DO_APP),
                    ),
                )
                .child(div().text_color(tema::texto_secundario()).child("No servidor, execute o comando parear e insira o código abaixo."))
                .children(despareamento)
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Endereço do servidor")).child(tela.servidor.clone()))
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Código de pareamento")).child(tela.codigo.clone()))
                .child(div().flex().flex_col().gap_1().child(rotulo_do_campo("Nome deste computador")).child(tela.nome.clone()))
                .children(aviso)
                .child(
                    botao("parear", if tela.ocupado { "Pareando…" } else { "Parear" }, true)
                        .on_click(cx.listener(|janela, _, _, cx| janela.parear(cx))),
                )
                .child(texto_pequeno(format!("Protocolo {VERSAO_PROTOCOLO}"), tema::texto_apagado()))
                .children(self.atualizacao.clone()),
        )
    }
}
