//! A tela "Integrações Google", aberta por cima da conversa ou do quadro, como a tela "Motores".
//!
//! Mostra o estado da conta e de cada um dos seis serviços (Gmail, Agenda, Drive, Docs, Slides e
//! Sheets), exibe exatamente o que será solicitado antes do consentimento OAuth, permite ativar
//! leitura e escrita separadamente por serviço e por bot, lista aprovações externas pendentes e
//! oferece desconexão imediata da conta.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::contrato::{
    AprovacaoGoogle, ConclusaoOAuthGoogle, DecisaoAprovacao, DecisaoAprovacaoDecisao, DesconexaoGoogle, IntegracaoGoogle,
    ListaAprovacoesGoogle, PermissoesGoogleDoBot, RespostaInicioOAuthGoogle, ServicoGoogle,
};
use awikabot_cliente::google::{
    CargaGoogle, EstadoIntegracaoGoogle, REDIRECT_PADRAO_OAUTH, SERVIDOR_ANTERIOR, nome_curto_do_servico, nome_do_servico,
    rotulo_do_servico_na_conta,
};
use awikabot_cliente::oauth_loopback::{ReceptorOAuthLoopback, RetornoOAuthLoopback};
use gpui::{Context, Entity, Focusable, Subscription, div, prelude::*, px};

use super::{Janela, SessaoAberta, Tela, botao, rotulo_do_campo, texto_pequeno};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

const LIMITE_CODIGO_OAUTH: usize = 2048;
const PRAZO_LOOPBACK_OAUTH: Duration = Duration::from_secs(600);

pub(super) struct TelaIntegracaoGoogle {
    pub(super) abertura: u64,
    pub(super) estado: EstadoIntegracaoGoogle,
    pub(super) codigo_oauth: Entity<CampoDeTexto>,
    cancelador_loopback: Option<Arc<AtomicBool>>,
    #[cfg(test)]
    pub(super) redirect_loopback: Option<String>,
    _assinatura: Subscription,
}

impl Drop for TelaIntegracaoGoogle {
    fn drop(&mut self) {
        self.parar_loopback();
    }
}

impl TelaIntegracaoGoogle {
    pub(super) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        if self.estado.oauth_em_andamento().is_some() { vec![&self.codigo_oauth] } else { Vec::new() }
    }

    fn parar_loopback(&mut self) {
        if let Some(cancelador) = self.cancelador_loopback.take() {
            cancelador.store(true, Ordering::Relaxed);
        }
    }
}

fn id_do_servico(servico: ServicoGoogle) -> &'static str {
    match servico {
        ServicoGoogle::Gmail => "gmail",
        ServicoGoogle::Calendar => "calendar",
        ServicoGoogle::Drive => "drive",
        ServicoGoogle::Docs => "docs",
        ServicoGoogle::Slides => "slides",
        ServicoGoogle::Sheets => "sheets",
    }
}

impl Janela {
    pub(super) fn abrir_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.google.is_some() {
            return;
        }
        sessao.formulario = None;
        sessao.pendencias = None;
        sessao.motores = None;
        sessao.formulario_do_quadro = None;
        sessao.aberturas_do_google += 1;
        let abertura = sessao.aberturas_do_google;
        let bot_inicial = sessao.selecionado.clone().or_else(|| sessao.bots.first().map(|b| b.id.clone()));
        let credencial = sessao.credencial.clone();

        let codigo_oauth = cx.new(|cx| CampoDeTexto::mascarado("Cole o código retornado pelo Google", LIMITE_CODIGO_OAUTH, cx));
        let assinatura = cx.subscribe(&codigo_oauth, |janela: &mut Self, _, _: &Confirmado, cx| janela.concluir_oauth_google(cx));

        let mut estado = EstadoIntegracaoGoogle::novo();
        if let Some(bot_id) = bot_inicial.clone() {
            estado.selecionar_bot(bot_id);
        }
        sessao.google = Some(TelaIntegracaoGoogle {
            abertura,
            estado,
            codigo_oauth,
            cancelador_loopback: None,
            #[cfg(test)]
            redirect_loopback: None,
            _assinatura: assinatura,
        });
        self.foco_pendente = Some(self.foco.clone());

        self.buscar_google(&credencial, cx);
        if let Some(bot_id) = bot_inicial {
            self.buscar_permissoes_google_do_bot(&credencial, abertura, bot_id, cx);
        }
        cx.notify();
    }

    pub(super) fn fechar_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.google.take().is_some() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    fn tela_do_google(&mut self, credencial: &Credencial, abertura: u64) -> Option<&mut TelaIntegracaoGoogle> {
        self.sessao_de(credencial)?.google.as_mut().filter(|tela| tela.abertura == abertura)
    }

    fn buscar_google(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let Some(tela) = self.sessao_de(credencial).and_then(|sessao| sessao.google.as_mut()) else { return };
        if !tela.estado.iniciar_busca() {
            return;
        }
        let abertura = tela.abertura;
        let revisao_no_pedido = self.sessao_de(credencial).map_or(0, |s| s.revisao_aprovacoes_google);
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.integracao_google(&do_pedido),
            move |janela, resposta, cx| janela.ao_buscar_google(&da_resposta, abertura, resposta, cx),
        );
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_aprovacoes_google(&do_pedido),
            move |janela, resposta, cx| janela.ao_buscar_aprovacoes_google(&da_resposta, abertura, revisao_no_pedido, resposta, cx),
        );
    }

    fn atualizar_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        let bot_e_abertura = sessao.google.as_ref().and_then(|tela| tela.estado.bot_selecionado().map(|id| (tela.abertura, id.to_owned())));
        self.buscar_google(&credencial, cx);
        if let Some((abertura, bot_id)) = bot_e_abertura {
            self.buscar_permissoes_google_do_bot(&credencial, abertura, bot_id, cx);
        }
        cx.notify();
    }

    fn ao_buscar_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<IntegracaoGoogle, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<IntegracaoGoogle>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
        tela.estado.aplicar_estado(resposta);
        cx.notify();
    }

    /// Busca em segundo plano as aprovações externas Google pendentes para manter o contador do cabeçalho em dia.
    pub(super) fn carregar_aprovacoes_google(&mut self, credencial: &Credencial, cx: &mut Context<Self>) {
        let revisao_no_pedido = self.sessao_de(credencial).map_or(0, |s| s.revisao_aprovacoes_google);
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_aprovacoes_google(&do_pedido),
            move |janela, resposta, cx| {
                if resposta == Err(ErroApi::NaoAutenticado) {
                    janela.conferir::<ListaAprovacoesGoogle>(&da_resposta, Err(ErroApi::NaoAutenticado), cx);
                    return;
                }
                if let Ok(lista) = resposta
                    && let Some(sessao) = janela.sessao_de(&da_resposta)
                {
                    if sessao.revisao_aprovacoes_google == revisao_no_pedido {
                        sessao.aprovacoes_google = lista.aprovacoes;
                    } else {
                        for aprov in lista.aprovacoes {
                            if !sessao.aprovacoes_google.iter().any(|atual| atual.id == aprov.id) {
                                sessao.aprovacoes_google.push(aprov);
                            }
                        }
                    }
                    cx.notify();
                }
            },
        );
    }

    fn ao_buscar_aprovacoes_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        revisao_no_pedido: u64,
        resposta: Result<ListaAprovacoesGoogle, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<ListaAprovacoesGoogle>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if &sessao.credencial != credencial {
            return;
        }
        if let Ok(ref lista) = resposta {
            if sessao.revisao_aprovacoes_google == revisao_no_pedido {
                sessao.aprovacoes_google = lista.aprovacoes.clone();
            } else {
                for aprov in &lista.aprovacoes {
                    if !sessao.aprovacoes_google.iter().any(|atual| atual.id == aprov.id) {
                        sessao.aprovacoes_google.push(aprov.clone());
                    }
                }
            }
        }
        let snapshot = sessao.aprovacoes_google.clone();
        let Some(tela) = sessao.google.as_mut().filter(|t| t.abertura == abertura) else { return };
        tela.estado.aplicar_aprovacoes(resposta.map(|_| ListaAprovacoesGoogle { aprovacoes: snapshot }));
        cx.notify();
    }

    fn buscar_permissoes_google_do_bot(&mut self, credencial: &Credencial, abertura: u64, bot_id: String, cx: &mut Context<Self>) {
        let (do_pedido, da_resposta, bot_req, bot_resp) = (credencial.clone(), credencial.clone(), bot_id.clone(), bot_id);
        self.em_segundo_plano(
            cx,
            move |api| api.permissoes_google_do_bot(&do_pedido, &bot_req),
            move |janela, resposta, cx| janela.ao_buscar_permissoes_google(&da_resposta, abertura, &bot_resp, resposta, cx),
        );
    }

    fn ao_buscar_permissoes_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        bot_id: &str,
        resposta: Result<PermissoesGoogleDoBot, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<PermissoesGoogleDoBot>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
        tela.estado.aplicar_permissoes_bot(bot_id, resposta);
        cx.notify();
    }

    fn alternar_escopo_oauth_google(&mut self, servico: ServicoGoogle, escrita: bool, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        tela.estado.alternar_escopo_oauth(servico, escrita);
        cx.notify();
    }

    fn iniciar_oauth_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        tela.parar_loopback();
        let receptor = ReceptorOAuthLoopback::abrir().ok();
        let redirect = receptor.as_ref().map_or_else(|| REDIRECT_PADRAO_OAUTH.to_owned(), ReceptorOAuthLoopback::redirect_uri);
        let Some(pedido) = tela.estado.preparar_inicio_oauth(&redirect) else {
            cx.notify();
            return;
        };
        let (credencial, abertura) = (sessao.credencial.clone(), tela.abertura);
        let (do_pedido, da_resposta) = (credencial.clone(), credencial);
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.iniciar_oauth_google(&do_pedido, &pedido),
            move |janela, resposta, cx| janela.ao_iniciar_oauth_google(&da_resposta, abertura, resposta, receptor, cx),
        );
    }

    fn ao_iniciar_oauth_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<RespostaInicioOAuthGoogle, ErroApi>,
        receptor: Option<ReceptorOAuthLoopback>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<RespostaInicioOAuthGoogle>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
        let estado_esperado = resposta.as_ref().ok().map(|r| r.estado.clone());
        let foco_codigo = tela.codigo_oauth.focus_handle(cx);
        tela.estado.aplicar_inicio_oauth(resposta);
        if let Some(estado_esperado) = estado_esperado {
            if let Some(receptor) = receptor {
                #[cfg(test)]
                {
                    tela.redirect_loopback = Some(receptor.redirect_uri());
                }
                tela.cancelador_loopback = Some(receptor.cancelador());
                let da_resposta = credencial.clone();
                let (envio, recebimento) = futures::channel::oneshot::channel();
                let _ = std::thread::Builder::new().name("awikabot-oauth-loopback".into()).spawn(move || {
                    let retorno = receptor.esperar(&estado_esperado, PRAZO_LOOPBACK_OAUTH);
                    let _ = envio.send(retorno);
                });
                cx.spawn(async move |esta, cx| {
                    if let Ok(retorno) = recebimento.await {
                        let _ = esta.update(cx, |janela, cx| janela.ao_retorno_loopback_oauth(&da_resposta, abertura, retorno, cx));
                    }
                })
                .detach();
            }
            self.foco_pendente = Some(foco_codigo);
        }
        cx.notify();
    }

    fn ao_retorno_loopback_oauth(&mut self, credencial: &Credencial, abertura: u64, retorno: RetornoOAuthLoopback, cx: &mut Context<Self>) {
        match retorno {
            RetornoOAuthLoopback::Cancelado => {}
            RetornoOAuthLoopback::Recusado => {
                let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
                tela.parar_loopback();
                tela.estado.cancelar_oauth();
                tela.estado.definir_aviso("Autorização Google cancelada no navegador.", true);
                cx.notify();
            }
            RetornoOAuthLoopback::Expirado => {
                let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
                tela.parar_loopback();
                if tela.estado.oauth_em_andamento().is_some() {
                    tela.estado.definir_aviso("O retorno automático expirou. Cole o código manualmente ou inicie outra autorização.", true);
                    cx.notify();
                }
            }
            RetornoOAuthLoopback::Codigo(codigo) => {
                let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
                tela.parar_loopback();
                let Some((codigo, estado)) = tela.estado.iniciar_conclusao_oauth(&codigo) else {
                    cx.notify();
                    return;
                };
                let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
                let pedido = ConclusaoOAuthGoogle { codigo, estado };
                cx.notify();
                self.em_segundo_plano(
                    cx,
                    move |api| api.concluir_oauth_google(&do_pedido, &pedido),
                    move |janela, resposta, cx| janela.ao_concluir_oauth_google(&da_resposta, abertura, resposta, cx),
                );
            }
        }
    }

    fn concluir_oauth_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        let digitado = tela.codigo_oauth.read(cx).texto().to_owned();
        let Some((codigo, estado)) = tela.estado.iniciar_conclusao_oauth(&digitado) else {
            cx.notify();
            return;
        };
        let (credencial, abertura) = (sessao.credencial.clone(), tela.abertura);
        let (do_pedido, da_resposta) = (credencial.clone(), credencial);
        let pedido = ConclusaoOAuthGoogle { codigo, estado };
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.concluir_oauth_google(&do_pedido, &pedido),
            move |janela, resposta, cx| janela.ao_concluir_oauth_google(&da_resposta, abertura, resposta, cx),
        );
    }

    fn ao_concluir_oauth_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<IntegracaoGoogle, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<IntegracaoGoogle>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(tela) = self.tela_do_google(credencial, abertura) else { return };
        let sucesso = resposta.is_ok();
        let campo = tela.codigo_oauth.clone();
        if sucesso {
            tela.parar_loopback();
        }
        tela.estado.aplicar_conclusao_oauth(resposta);
        if sucesso {
            campo.update(cx, |campo, cx| campo.definir("", cx));
        }
        cx.notify();
    }

    fn cancelar_oauth_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        let campo = tela.codigo_oauth.clone();
        tela.parar_loopback();
        tela.estado.cancelar_oauth();
        campo.update(cx, |campo, cx| campo.definir("", cx));
        cx.notify();
    }

    fn desconectar_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        if !tela.estado.iniciar_desconexao() {
            return;
        }
        let (credencial, abertura) = (sessao.credencial.clone(), tela.abertura);
        let (do_pedido, da_resposta) = (credencial.clone(), credencial);
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.desconectar_google(&do_pedido),
            move |janela, resposta, cx| janela.ao_desconectar_google(&da_resposta, abertura, resposta, cx),
        );
    }

    fn ao_desconectar_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<DesconexaoGoogle, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<DesconexaoGoogle>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if &sessao.credencial != credencial {
            return;
        }
        let ok = resposta.is_ok();
        if ok {
            sessao.aprovacoes_google.clear();
            sessao.revisao_aprovacoes_google += 1;
        }
        let Some(tela) = sessao.google.as_mut().filter(|t| t.abertura == abertura) else { return };
        if ok {
            tela.parar_loopback();
        }
        tela.estado.aplicar_desconexao(resposta);
        cx.notify();
        if ok {
            self.buscar_google(credencial, cx);
        }
    }

    fn selecionar_bot_google(&mut self, bot_id: String, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        if !tela.estado.selecionar_bot(bot_id.clone()) {
            return;
        }
        let (credencial, abertura) = (sessao.credencial.clone(), tela.abertura);
        cx.notify();
        self.buscar_permissoes_google_do_bot(&credencial, abertura, bot_id, cx);
    }

    fn alternar_permissao_bot_google(&mut self, servico: ServicoGoogle, escrita: bool, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        tela.estado.alternar_permissao_bot(servico, escrita);
        cx.notify();
    }

    fn salvar_permissoes_bot_google(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        let Some((bot_id, pedido)) = tela.estado.preparar_salvar_permissoes() else { return };
        let (credencial, abertura) = (sessao.credencial.clone(), tela.abertura);
        let (do_pedido, da_resposta, bot_req, bot_resp) = (credencial.clone(), credencial, bot_id.clone(), bot_id);
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.atualizar_permissoes_google_do_bot(&do_pedido, &bot_req, &pedido),
            move |janela, resposta, cx| janela.ao_salvar_permissoes_bot_google(&da_resposta, abertura, &bot_resp, resposta, cx),
        );
    }

    fn ao_salvar_permissoes_bot_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        bot_id: &str,
        resposta: Result<PermissoesGoogleDoBot, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<PermissoesGoogleDoBot>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if &sessao.credencial != credencial {
            return;
        }
        if let Ok(ref permissoes) = resposta {
            let ativos: Vec<ServicoGoogle> = permissoes.permissoes.iter().filter(|p| p.leitura || p.escrita).map(|p| p.servico).collect();
            sessao.bots.definir_servicos_google(bot_id, (!ativos.is_empty()).then_some(ativos));
        }
        let Some(tela) = sessao.google.as_mut().filter(|t| t.abertura == abertura) else { return };
        tela.estado.aplicar_salvar_permissoes(bot_id, resposta);
        cx.notify();
    }

    fn decidir_aprovacao_google(&mut self, aprovacao_id: String, decisao: DecisaoAprovacaoDecisao, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Some(tela) = &mut sessao.google else { return };
        let (credencial, abertura) = (sessao.credencial.clone(), tela.abertura);
        let (do_pedido, da_resposta, id_req, id_resp) = (credencial.clone(), credencial, aprovacao_id.clone(), aprovacao_id);
        self.em_segundo_plano(
            cx,
            move |api| api.decidir_aprovacao_google(&do_pedido, &id_req, &DecisaoAprovacao { decisao }),
            move |janela, resposta, cx| janela.ao_decidir_aprovacao_google(&da_resposta, abertura, &id_resp, resposta, cx),
        );
    }

    fn ao_decidir_aprovacao_google(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        aprovacao_id: &str,
        resposta: Result<AprovacaoGoogle, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if resposta == Err(ErroApi::NaoAutenticado) {
            self.conferir::<AprovacaoGoogle>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if &sessao.credencial != credencial {
            return;
        }
        if resposta.is_ok() {
            sessao.aprovacoes_google.retain(|a| a.id != aprovacao_id);
            sessao.revisao_aprovacoes_google += 1;
        }
        let Some(tela) = sessao.google.as_mut().filter(|t| t.abertura == abertura) else { return };
        tela.estado.aplicar_decisao(aprovacao_id, resposta);
        cx.notify();
    }

    /// A tela "Integrações Google", no lugar da conversa ou do quadro.
    pub(super) fn desenhar_google(&self, sessao: &SessaoAberta, tela: &TelaIntegracaoGoogle, cx: &mut Context<Self>) -> gpui::Div {
        let corpo = match tela.estado.carga() {
            CargaGoogle::Carregando => div().text_color(tema::texto_secundario()).child("Consultando a integração com o Google…"),
            CargaGoogle::ServidorAnterior => {
                div().text_color(tema::estado_de_aviso()).debug_selector(|| "google-servidor-anterior".into()).child(SERVIDOR_ANTERIOR)
            }
            CargaGoogle::Falhou(motivo) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .child(div().text_color(tema::estado_de_erro()).debug_selector(|| "google-erro-carga".into()).child(motivo.clone()))
                .child(
                    botao("google-tentar-de-novo", "Tentar de novo", false)
                        .debug_selector(|| "google-tentar-de-novo".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.atualizar_google(cx))),
                ),
            CargaGoogle::Pronta(integracao) => self.desenhar_google_pronta(sessao, tela, integracao, cx),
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
                    .child(
                        div().flex_1().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Integrações Google"),
                    )
                    .when(matches!(tela.estado.carga(), CargaGoogle::Pronta(_)), |cabecalho| {
                        if tela.estado.buscando() {
                            cabecalho.child(texto_pequeno("Atualizando…", tema::texto_secundario()))
                        } else {
                            cabecalho.child(
                                botao("google-atualizar", "Atualizar", false)
                                    .debug_selector(|| "google-atualizar".into())
                                    .on_click(cx.listener(|janela, _, _, cx| janela.atualizar_google(cx))),
                            )
                        }
                    })
                    .child(
                        botao("fechar-google", "Fechar", false)
                            .debug_selector(|| "fechar-google".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_google(cx))),
                    ),
            )
            .child(
                div().id("tela-google").flex_1().min_h_0().overflow_y_scroll().p_4().child(
                    div()
                        .w_full()
                        .max_w(px(620.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_color(tema::texto_secundario()).child(
                            "Conecte uma conta Google uma vez e escolha leitura e escrita separadamente por serviço e por bot. Tokens ficam só no servidor (fora do banco e dos backups), e ações externas sempre exigem aprovação.",
                        ))
                        .children(tela.estado.aviso().map(|aviso| {
                            texto_pequeno(aviso.texto.clone(), if aviso.erro { tema::estado_de_erro() } else { tema::estado_ok() })
                                .debug_selector(|| "google-aviso".into())
                        }))
                        .child(corpo),
                ),
            )
    }

    fn desenhar_google_pronta(
        &self,
        sessao: &SessaoAberta,
        tela: &TelaIntegracaoGoogle,
        integracao: &IntegracaoGoogle,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // 1. Cartão de estado da conta e dos 6 serviços
        let situacao_conta = if integracao.conectada {
            match &integracao.conta_rotulo {
                Some(rotulo) => format!("Conta conectada ({rotulo})"),
                None => "Conta Google conectada".into(),
            }
        } else {
            "Nenhuma conta Google conectada".into()
        };
        let contagem = format!("{} de {} serviços conectados", integracao.servicos_conectados, integracao.servicos.len());

        let cartao_conta = div()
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
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_color(if integracao.conectada { tema::estado_ok() } else { tema::texto_forte() })
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .debug_selector(|| "google-estado-conta".into())
                            .child(situacao_conta),
                    )
                    .child(texto_pequeno(contagem, tema::texto_secundario()).flex_none().debug_selector(|| "google-contagem".into())),
            )
            .when(!integracao.oauth_configurado, |c| {
                c.child(texto_pequeno(
                    "Configure AWIKA_GOOGLE_CLIENT_ID no servidor para habilitar o fluxo OAuth.",
                    tema::estado_de_aviso(),
                ))
            })
            .children(integracao.servicos.iter().map(|servico| {
                let id_serv = id_do_servico(servico.servico);
                let ativo = servico.leitura_concedida || servico.escrita_concedida;
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .debug_selector(move || format!("google-servico-{id_serv}"))
                    .child(div().text_color(tema::texto_forte()).child(servico.nome.clone()))
                    .child(texto_pequeno(
                        rotulo_do_servico_na_conta(servico),
                        if ativo { tema::estado_ok() } else { tema::texto_apagado() },
                    ))
            }))
            .when(integracao.conectada, |c| {
                c.child(
                    div().pt_1().flex().items_center().gap_2().child(
                        botao(
                            "google-desconectar",
                            if tela.estado.ocupado() { "Desconectando…" } else { "Desconectar conta Google" },
                            false,
                        )
                        .debug_selector(|| "google-desconectar".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.desconectar_google(cx))),
                    ),
                )
            });

        // 2. Cartão de seleção prévia e consentimento OAuth
        let previstos = tela.estado.escopos_previstos();
        let cartao_oauth = div()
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
                    .text_color(tema::texto_forte())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Conectar ou atualizar consentimento OAuth"),
            )
            .child(texto_pequeno(
                "Escolha abaixo o que será solicitado ao Google antes de abrir a tela de consentimento:",
                tema::texto_secundario(),
            ))
            .children(tela.estado.selecao_oauth().iter().enumerate().map(|(indice, escolha)| {
                let servico = escolha.servico;
                let id_serv = id_do_servico(servico);
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().min_w_0().text_color(tema::texto()).child(nome_do_servico(servico)))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                botao(("google-oauth-l", indice), "Leitura", escolha.leitura)
                                    .debug_selector(move || format!("google-oauth-leitura-{id_serv}"))
                                    .on_click(cx.listener(move |janela, _, _, cx| janela.alternar_escopo_oauth_google(servico, false, cx))),
                            )
                            .child(
                                botao(("google-oauth-e", indice), "Escrita", escolha.escrita)
                                    .debug_selector(move || format!("google-oauth-escrita-{id_serv}"))
                                    .on_click(cx.listener(move |janela, _, _, cx| janela.alternar_escopo_oauth_google(servico, true, cx))),
                            ),
                    )
            }))
            .when(!previstos.is_empty(), |c| {
                c.child(
                    div()
                        .min_w_0()
                        .p_2()
                        .rounded_sm()
                        .bg(tema::painel())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .debug_selector(|| "google-previa-escopos".into())
                        .child(rotulo_do_campo("Será solicitado no consentimento"))
                        .children(previstos.iter().map(|item| {
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(texto_pequeno(item.rotulo.clone(), tema::texto()))
                                .child(texto_pequeno(item.escopo.clone(), tema::texto_apagado()))
                        })),
                )
            })
            .child(
                div().flex().items_center().gap_2().child(
                    botao("google-iniciar-oauth", if tela.estado.ocupado() { "Preparando…" } else { "Preparar autorização Google" }, true)
                        .debug_selector(|| "google-iniciar-oauth".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.iniciar_oauth_google(cx))),
                ),
            )
            .when_some(tela.estado.oauth_em_andamento(), |c, oauth| {
                let url = oauth.url_autorizacao.clone();
                c.child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .bg(tema::painel())
                        .flex()
                        .flex_col()
                        .gap_2()
                        .debug_selector(|| "google-oauth-pendente".into())
                        .child(rotulo_do_campo("Concluir autorização"))
                        .child(
                            div().flex().items_center().gap_2().child(
                                botao("google-abrir-navegador", "Abrir consentimento no navegador", false)
                                    .debug_selector(|| "google-abrir-navegador".into())
                                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                            ),
                        )
                        .child(div().debug_selector(|| "google-codigo-oauth".into()).child(tela.codigo_oauth.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    botao("google-concluir-oauth", "Concluir conexão", true)
                                        .debug_selector(|| "google-concluir-oauth".into())
                                        .on_click(cx.listener(|janela, _, _, cx| janela.concluir_oauth_google(cx))),
                                )
                                .child(
                                    botao("google-cancelar-oauth", "Cancelar", false)
                                        .debug_selector(|| "google-cancelar-oauth".into())
                                        .on_click(cx.listener(|janela, _, _, cx| janela.cancelar_oauth_google(cx))),
                                ),
                        ),
                )
            });

        // 3. Cartão de permissões separadas por bot e por serviço
        let bots_chips = sessao.bots.iter().enumerate().map(|(indice, bot)| {
            let selecionado = tela.estado.bot_selecionado() == Some(bot.id.as_str());
            let bot_id = bot.id.clone();
            botao(("google-bot", indice), bot.nome.clone(), selecionado)
                .debug_selector(move || format!("google-bot-{indice}"))
                .on_click(cx.listener(move |janela, _, _, cx| janela.selecionar_bot_google(bot_id.clone(), cx)))
        });

        let cartao_bots = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(tema::elevado())
            .border_1()
            .border_color(tema::divisoria())
            .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child("Permissões por bot"))
            .child(texto_pequeno(
                "Todo bot começa com acessos desligados. A delegação nunca transfere permissões de um bot para outro.",
                tema::texto_secundario(),
            ))
            .when(sessao.bots.is_empty(), |c| c.child(texto_pequeno("Crie um bot para configurar acessos Google.", tema::texto_apagado())))
            .when(!sessao.bots.is_empty(), |c| {
                c.child(div().flex().flex_wrap().gap_2().children(bots_chips))
                    .when(tela.estado.carregando_permissoes(), |c| {
                        c.child(texto_pequeno("Carregando permissões do bot…", tema::texto_secundario()))
                    })
                    .when(!tela.estado.carregando_permissoes() && tela.estado.bot_selecionado().is_some(), |c| {
                        c.children(tela.estado.permissoes_bot().iter().enumerate().map(|(indice, perm)| {
                            let servico = perm.servico;
                            let id_serv = id_do_servico(servico);
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(div().min_w_0().text_color(tema::texto()).child(nome_do_servico(servico)))
                                .child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            botao(("google-bot-l", indice), "Leitura", perm.leitura)
                                                .debug_selector(move || format!("google-bot-leitura-{id_serv}"))
                                                .on_click(cx.listener(move |janela, _, _, cx| {
                                                    janela.alternar_permissao_bot_google(servico, false, cx)
                                                })),
                                        )
                                        .child(
                                            botao(("google-bot-e", indice), "Escrita", perm.escrita)
                                                .debug_selector(move || format!("google-bot-escrita-{id_serv}"))
                                                .on_click(cx.listener(move |janela, _, _, cx| {
                                                    janela.alternar_permissao_bot_google(servico, true, cx)
                                                })),
                                        ),
                                )
                        }))
                        .child(
                            div().pt_1().flex().items_center().gap_2().child(
                                botao(
                                    "google-salvar-permissoes",
                                    if tela.estado.salvando_permissoes() { "Salvando…" } else { "Salvar permissões do bot" },
                                    true,
                                )
                                .debug_selector(|| "google-salvar-permissoes".into())
                                .on_click(cx.listener(|janela, _, _, cx| janela.salvar_permissoes_bot_google(cx))),
                            ),
                        )
                    })
            });

        // 4. Cartão de aprovações externas pendentes (quando houver)
        let aprovacoes = tela.estado.aprovacoes();
        let cartao_aprovacoes = (!aprovacoes.is_empty()).then(|| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_md()
                .bg(tema::elevado())
                .border_1()
                .border_color(tema::estado_de_aviso())
                .debug_selector(|| "google-aprovacoes".into())
                .child(
                    div()
                        .text_color(tema::estado_de_aviso())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Ações externas Google aguardando aprovação"),
                )
                .children(aprovacoes.iter().enumerate().map(|(indice, aprov)| {
                    let id_ap = aprov.id.clone();
                    let id_ne = aprov.id.clone();
                    let nome_bot = sessao.bots.iter().find(|b| b.id == aprov.bot_id).map_or("Bot", |b| b.nome.as_str());
                    div()
                        .min_w_0()
                        .p_2()
                        .rounded_sm()
                        .bg(tema::painel())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(format!(
                            "{nome_bot} · {} · {}",
                            nome_curto_do_servico(aprov.servico),
                            aprov.operacao
                        )))
                        .child(texto_pequeno(format!("Destino: {}", aprov.destino), tema::texto_secundario()))
                        .child(div().text_color(tema::texto()).child(aprov.resumo.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    botao(("google-aprovar", indice), "Aprovar", true)
                                        .debug_selector(move || format!("google-aprovar-{indice}"))
                                        .on_click(cx.listener(move |janela, _, _, cx| {
                                            janela.decidir_aprovacao_google(id_ap.clone(), DecisaoAprovacaoDecisao::Aprovar, cx)
                                        })),
                                )
                                .child(
                                    botao(("google-negar", indice), "Negar", false)
                                        .debug_selector(move || format!("google-negar-{indice}"))
                                        .on_click(cx.listener(move |janela, _, _, cx| {
                                            janela.decidir_aprovacao_google(id_ne.clone(), DecisaoAprovacaoDecisao::Negar, cx)
                                        })),
                                ),
                        )
                }))
        });

        // Aprovações pendentes vêm primeiro: quem clica em "Google (N)" ou no aviso vê o pedido sem rolar.
        div().flex().flex_col().gap_3().children(cartao_aprovacoes).child(cartao_conta).child(cartao_oauth).child(cartao_bots)
    }
}
