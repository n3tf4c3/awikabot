//! A tela "Motores", para escolher assinatura ou chave de API por motor de agente.

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::contrato::{AcessoDoMotor, ListaAcessos, ModoDeAcesso};
use awikabot_cliente::motores::{self, Lista, Motores, Operacao, rotulo_da_assinatura, rotulo_do_modo};
use gpui::{Context, Entity, Subscription, div, prelude::*, px};

use super::{Janela, LIMITE_DO_CAMPO_DA_CHAVE, Tela, botao, rotulo_do_campo, texto_pequeno};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

/// O campo da chave de API de um motor, na tela "Motores".
pub(super) struct CampoDaChave {
    pub(super) motor: String,
    pub(super) campo: Entity<CampoDeTexto>,
    _assinatura: Subscription,
}

/// A tela "Motores", aberta no lugar da conversa: o acesso de cada motor, a assinatura ou uma chave
/// de API. A chave digitada fica só no campo dela, que é mascarado, e sai dele quando o servidor a
/// guarda: não vai para rascunho, disco nem preferência.
pub(super) struct TelaDeMotores {
    /// Qual abertura da tela é esta: a resposta de um pedido de uma abertura anterior não mexe nela.
    pub(super) abertura: u64,
    pub(super) estado: Motores,
    /// Um campo por motor, na ordem da lista.
    pub(super) chaves: Vec<CampoDaChave>,
}

impl TelaDeMotores {
    pub(super) fn campo_da_chave(&self, motor: &str) -> Option<&Entity<CampoDeTexto>> {
        self.chaves.iter().find(|chave| chave.motor == motor).map(|chave| &chave.campo)
    }
}

/// De onde saiu um pedido da tela "Motores": a sessão, a abertura da tela e o motor.
struct PedidoDeMotor {
    credencial: Credencial,
    pub(super) abertura: u64,
    pub(super) motor: String,
}

impl Janela {
    // --- Motores -------------------------------------------------------------------

    /// Abre a tela "Motores" no lugar da conversa, ou do formulário, e busca o acesso de cada motor.
    pub(super) fn abrir_motores(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.motores.is_some() {
            return;
        }
        sessao.formulario = None;
        sessao.pendencias = None;
        sessao.google = None;
        sessao.aberturas_dos_motores += 1;
        sessao.motores = Some(TelaDeMotores { abertura: sessao.aberturas_dos_motores, estado: Motores::default(), chaves: Vec::new() });
        let credencial = sessao.credencial.clone();
        // O teclado sai do campo de mensagem, que deixa a tela; vai para o campo da primeira chave
        // quando a lista chegar.
        self.foco_pendente = Some(self.foco.clone());
        self.buscar_acessos(&credencial, cx);
        cx.notify();
    }

    pub(super) fn fechar_motores(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.motores.take().is_some() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    /// A tela "Motores" da sessão `credencial`, se ela ainda for a desta abertura.
    fn tela_de_motores(&mut self, credencial: &Credencial, abertura: u64) -> Option<&mut TelaDeMotores> {
        self.sessao_de(credencial)?.motores.as_mut().filter(|tela| tela.abertura == abertura)
    }

    /// Busca o acesso de cada motor. Uma busca pedida antes da resposta de um pedido da tela é
    /// mais velha que ela: não desfaz o que a resposta trouxe, e é refeita.
    fn buscar_acessos(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let Some(tela) = self.sessao_de(credencial).and_then(|sessao| sessao.motores.as_mut()) else { return };
        if tela.estado.buscando() {
            return;
        }
        let (abertura, revisao) = (tela.abertura, tela.estado.buscar());
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_acessos(&do_pedido),
            move |janela, resposta, cx| janela.ao_buscar_acessos(&da_resposta, abertura, revisao, resposta, cx),
        );
    }

    fn ao_buscar_acessos(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        revisao: u64,
        resposta: Result<ListaAcessos, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<ListaAcessos>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_de_motores(credencial, abertura) else { return };
        let de_novo = tela.estado.aplicar_busca(resposta.map(|lista| lista.acessos), revisao);
        // Um campo de chave para cada motor da lista; o de um motor que continua fica com o que tinha.
        let mut antes = std::mem::take(&mut tela.chaves);
        let ordem: Vec<String> = tela.estado.acessos().iter().map(|acesso| acesso.motor.clone()).collect();
        for motor in ordem {
            let chave = match antes.iter().position(|chave| chave.motor == motor) {
                Some(posicao) => antes.swap_remove(posicao),
                None => {
                    let campo = cx.new(|cx| CampoDeTexto::mascarado("Cole aqui a chave de API", LIMITE_DO_CAMPO_DA_CHAVE, cx));
                    let do_campo = motor.clone();
                    // Enter no campo guarda a chave, como o botão.
                    let assinatura =
                        cx.subscribe(&campo, move |janela: &mut Self, _, _: &Confirmado, cx| janela.guardar_chave(&do_campo, cx));
                    CampoDaChave { motor, campo, _assinatura: assinatura }
                }
            };
            tela.chaves.push(chave);
        }
        cx.notify();
        if de_novo {
            self.buscar_acessos(credencial, cx);
        }
    }

    /// Atualiza os estados já conhecidos pelo servidor sem iniciar login nem renovar a assinatura.
    fn buscar_acessos_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        self.buscar_acessos(&credencial, cx);
        cx.notify();
    }

    /// "Assinatura" ou "Chave de API".
    fn escolher_acesso(&mut self, motor: &str, modo: ModoDeAcesso, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.motores else { return };
        if !tela.estado.pedir_escolha(motor, modo) {
            return;
        }
        let origem = PedidoDeMotor { credencial: sessao.credencial.clone(), abertura: tela.abertura, motor: motor.to_owned() };
        self.mandar_pedido_de_motor(
            origem,
            Operacao::Escolher(modo),
            None,
            move |api, credencial, motor| api.escolher_acesso(credencial, motor, modo),
            cx,
        );
    }

    /// "Guardar chave", ou Enter no campo da chave. A chave sai do campo só quando o servidor a guarda.
    fn guardar_chave(&mut self, motor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.motores else { return };
        let Some(campo) = tela.campo_da_chave(motor) else { return };
        let digitado = campo.read(cx).texto().to_owned();
        let Some(chave) = tela.estado.pedir_guardar(motor, &digitado) else {
            // Fora do formato: o motivo aparece no motor, e nada sai do app.
            cx.notify();
            return;
        };
        let origem = PedidoDeMotor { credencial: sessao.credencial.clone(), abertura: tela.abertura, motor: motor.to_owned() };
        self.mandar_pedido_de_motor(
            origem,
            Operacao::GuardarChave,
            Some(digitado),
            move |api, credencial, motor| api.guardar_chave(credencial, motor, &chave),
            cx,
        );
    }

    fn apagar_chave(&mut self, motor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.motores else { return };
        if !tela.estado.pedir_apagar(motor) {
            return;
        }
        let origem = PedidoDeMotor { credencial: sessao.credencial.clone(), abertura: tela.abertura, motor: motor.to_owned() };
        self.mandar_pedido_de_motor(origem, Operacao::ApagarChave, None, |api, credencial, motor| api.apagar_chave(credencial, motor), cx);
    }

    /// Manda o pedido de um motor, já marcado como em curso na tela, e leva a resposta à abertura da
    /// tela que o fez. `enviado` é o texto do campo da chave quando ela saiu.
    fn mandar_pedido_de_motor(
        &mut self,
        origem: PedidoDeMotor,
        operacao: Operacao,
        enviado: Option<String>,
        pedido: impl FnOnce(&Api, &Credencial, &str) -> Result<AcessoDoMotor, ErroApi> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let (credencial, motor) = (origem.credencial.clone(), origem.motor.clone());
        self.em_segundo_plano(
            cx,
            move |api| pedido(&api, &credencial, &motor),
            move |janela, resposta, cx| janela.ao_mudar_acesso(&origem, operacao, resposta, enviado.as_deref(), cx),
        );
    }

    /// A resposta de um pedido da tela "Motores".
    fn ao_mudar_acesso(
        &mut self,
        origem: &PedidoDeMotor,
        operacao: Operacao,
        resposta: Result<AcessoDoMotor, ErroApi>,
        enviado: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let PedidoDeMotor { credencial, abertura, motor } = origem;
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<AcessoDoMotor>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_de_motores(credencial, *abertura) else { return };
        let depois = tela.estado.ao_responder(motor, operacao, resposta);
        if depois.limpar_o_campo
            && let Some(campo) = tela.campo_da_chave(motor).cloned()
            // Sai do campo a chave que foi guardada; o que a pessoa digitou depois de pedir fica.
            && Some(campo.read(cx).texto()) == enviado
        {
            campo.update(cx, |campo, cx| campo.definir("", cx));
        }
        cx.notify();
        if depois.buscar_a_lista {
            self.buscar_acessos(credencial, cx);
        }
    }

    /// O cartão de um motor na tela "Motores": a assinatura no servidor, a escolha do acesso e a
    /// chave de API. Os nomes de teste levam o id do motor, como `acesso-codex-chave`.
    fn desenhar_motor(&self, tela: &TelaDeMotores, acesso: &AcessoDoMotor, indice: usize, cx: &mut Context<Self>) -> gpui::Div {
        let motor = acesso.motor.clone();
        let em_curso = tela.estado.em_curso(&motor);
        let seletor = |nome: &str| {
            let seletor = format!("{nome}-{motor}");
            move || seletor
        };
        let escolha = [(ModoDeAcesso::Assinatura, "acesso-assinatura", "assinatura"), (ModoDeAcesso::Chave, "acesso-chave", "chave")].map(
            |(modo, id, sufixo)| {
                let (do_seletor, do_clique) = (motor.clone(), motor.clone());
                botao((id, indice), rotulo_do_modo(modo), acesso.modo == modo)
                    .debug_selector(move || format!("acesso-{do_seletor}-{sufixo}"))
                    .on_click(cx.listener(move |janela, _, _, cx| janela.escolher_acesso(&do_clique, modo, cx)))
            },
        );
        let guardar = {
            let motor = motor.clone();
            let rotulo = if em_curso == Some(Operacao::GuardarChave) { Operacao::GuardarChave.rotulo_em_curso() } else { "Guardar chave" };
            botao(("guardar-chave", indice), rotulo, true)
                .debug_selector(seletor("guardar-chave"))
                .on_click(cx.listener(move |janela, _, _, cx| janela.guardar_chave(&motor, cx)))
        };
        let apagar = acesso.chave_guardada.then(|| {
            let motor = motor.clone();
            let rotulo = if em_curso == Some(Operacao::ApagarChave) { Operacao::ApagarChave.rotulo_em_curso() } else { "Apagar chave" };
            botao(("apagar-chave", indice), rotulo, false)
                .debug_selector(seletor("apagar-chave"))
                .on_click(cx.listener(move |janela, _, _, cx| janela.apagar_chave(&motor, cx)))
        });
        // O desfecho do último pedido, ou o que está a caminho do servidor.
        let situacao = match (em_curso, tela.estado.aviso(&motor)) {
            (Some(operacao), _) => Some(texto_pequeno(operacao.rotulo_em_curso(), tema::texto_secundario())),
            (None, Some(aviso)) => {
                Some(texto_pequeno(aviso.texto.clone(), if aviso.erro { tema::estado_de_erro() } else { tema::estado_ok() }))
            }
            (None, None) => None,
        };
        let guardada = if acesso.chave_guardada {
            "Há uma chave guardada no servidor. Uma nova toma o lugar dela."
        } else {
            "Nenhuma chave guardada."
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::divisoria())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(acesso.nome.clone()))
                    .when(!acesso.pronto, |linha| {
                        linha.child(texto_pequeno("em prova", tema::estado_de_aviso()).debug_selector(seletor("em-prova")))
                    }),
            )
            .child(
                texto_pequeno(
                    format!("Assinatura no servidor: {}", rotulo_da_assinatura(acesso)),
                    if motores::alerta_da_assinatura(acesso) { tema::estado_de_aviso() } else { tema::texto_secundario() },
                )
                .debug_selector(seletor("assinatura")),
            )
            .child(rotulo_do_campo("Acesso"))
            .child(div().flex().items_center().gap_2().children(escolha))
            .when(motores::troca_as_conversas(&motor), |cartao| {
                cartao.child(
                    texto_pequeno(motores::aviso_de_conversa_nova(&acesso.nome), tema::estado_de_aviso())
                        .debug_selector(seletor("aviso-de-conversa-nova")),
                )
            })
            .child(rotulo_do_campo("Chave de API"))
            .children(tela.campo_da_chave(&motor).map(|campo| div().debug_selector(seletor("chave")).child(campo.clone())))
            .child(texto_pequeno(guardada, tema::texto_apagado()))
            .child(div().flex().items_center().gap_2().child(guardar).children(apagar))
            .children(situacao.map(|situacao| situacao.debug_selector(seletor("aviso"))))
    }

    /// A tela "Motores", no lugar da conversa.
    pub(super) fn desenhar_motores(&self, tela: &TelaDeMotores, cx: &mut Context<Self>) -> gpui::Div {
        let conteudo = match tela.estado.lista() {
            Lista::Carregando => div().text_color(tema::texto_secundario()).child("Buscando os motores…"),
            Lista::ServidorAnterior => div()
                .text_color(tema::estado_de_aviso())
                .debug_selector(|| "motores-servidor-anterior".into())
                .child(motores::SERVIDOR_ANTERIOR),
            Lista::Falhou(motivo) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .child(div().text_color(tema::estado_de_erro()).debug_selector(|| "motores-sem-lista".into()).child(motivo.clone()))
                .child(
                    botao("motores-buscar-de-novo", "Tentar de novo", false)
                        .debug_selector(|| "motores-buscar-de-novo".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_acessos_de_novo(cx))),
                ),
            Lista::Pronta(acessos) => div()
                .flex()
                .flex_col()
                .gap_3()
                .children(tela.estado.aviso_da_tela().map(|aviso| div().text_color(tema::estado_de_aviso()).child(aviso.to_owned())))
                .children(acessos.iter().enumerate().map(|(indice, acesso)| self.desenhar_motor(tela, acesso, indice, cx))),
        };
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
                    .child(div().flex_1().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Motores"))
                    .child(
                        botao("motores-integracoes-google", "Integrações Google", false)
                            .debug_selector(|| "motores-integracoes-google".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.abrir_google(cx))),
                    )
                    .when(matches!(tela.estado.lista(), Lista::Pronta(_)), |linha| {
                        if tela.estado.buscando() {
                            linha.child(texto_pequeno("Atualizando…", tema::texto_secundario()))
                        } else {
                            linha.child(
                                botao("motores-atualizar", "Atualizar", false)
                                    .debug_selector(|| "motores-atualizar".into())
                                    .on_click(cx.listener(|janela, _, _, cx| janela.buscar_acessos_de_novo(cx))),
                            )
                        }
                    })
                    .child(
                        botao("fechar-motores", "Fechar", false)
                            .debug_selector(|| "fechar-motores".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_motores(cx))),
                    ),
            )
            .child(
                div().id("tela-de-motores").flex_1().min_h_0().overflow_y_scroll().p_4().child(
                    div()
                        .w_full()
                        .max_w(px(560.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_color(tema::texto_secundario()).child(
                            "O acesso vale para os bots sem escolha própria. A chave fica no servidor e não volta ao app. Na versão nova do servidor, guardar uma chave bloqueia o terminal de todos os bots, mesmo se usarem assinatura.",
                        ))
                        .child(conteudo),
                ),
            )
    }
}
