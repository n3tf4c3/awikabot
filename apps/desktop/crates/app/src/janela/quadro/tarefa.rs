//! A tarefa aberta, a navegação a partir do aviso de aprovação ou do bot, e a lista de arquivadas.

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::aprovacoes::{Item, intercalar};
use awikabot_cliente::contrato::{AprovacaoEstado, Evento, ListaMensagens, ListaPassagens, ListaTarefasArquivadas, Tarefa};
use awikabot_cliente::conversa::Efeito;
use awikabot_cliente::cor_do_bot::cor_automatica;
use awikabot_cliente::gasto::{ROTULO_DA_CONTA, conta_da_tarefa};
use awikabot_cliente::quadro::{
    AGUARDA_PARECER, Acao, EfeitoNoQuadro, NotaDaPassagem, RevisaoNaTela, buscar_arquivadas, cursor_das_arquivadas, dados_da_tarefa,
    frase_do_bot_revisando, juntar_arquivadas, linha_da_passagem, mensagem_da_recusa, revisao_na_tela_com_revisor, rotulo_da_coluna,
};
use awikabot_cliente::recarga::Carga;
use gpui::{Context, div, prelude::*, px};

use super::super::{
    Janela, SessaoAberta, Tela, acompanhar_o_fim, botao, cor_de, ir_ao_fim, no_fim, posicao_na_conversa, rotulo_do_campo, texto_pequeno,
};
use super::{AVISO_DE_TAREFA_ARQUIVADA, Arquivadas, FILHOS_ANTES_DA_CONVERSA, IdaATarefa, Lugar, QuadroAberto, TarefaAberta, cor_do_selo};
use crate::tema;

/// A tarefa aberta desta abertura, na tela ou por baixo da lista de arquivadas. `None` se a pessoa
/// já a fechou, abriu outra, ou se o app pediu tudo de novo depois de perder eventos: a resposta
/// de um pedido só vale para a abertura que o fez.
fn tarefa_da_abertura<'a>(lugar: &'a mut Lugar, abertura: u64, tarefa_id: &str) -> Option<&'a mut TarefaAberta> {
    let Lugar::Quadro(aberto) = lugar else { return None };
    aberto.abertas().find(|aberta| aberta.abertura == abertura && aberta.tarefa_id == tarefa_id)
}

/// A tarefa de quem é o evento, quando ele mexe na conversa de uma tarefa: os eventos de turno
/// dela e os pedidos de aprovação feitos nela.
fn tarefa_do_evento(evento: &Evento) -> Option<&str> {
    match evento {
        Evento::TarefaTurnoIniciado { tarefa_id, .. }
        | Evento::TarefaTexto { tarefa_id, .. }
        | Evento::TarefaTurnoTerminado { tarefa_id, .. } => Some(tarefa_id),
        Evento::AprovacaoPedida { aprovacao } | Evento::AprovacaoResolvida { aprovacao } => aprovacao.tarefa_id.as_deref(),
        _ => None,
    }
}

/// O nome de teste do botão de cada ação, na tarefa aberta.
fn seletor_da_acao(acao: Acao) -> &'static str {
    match acao {
        Acao::PorNaFila => "tarefa-por-na-fila",
        Acao::TirarDaFila => "tarefa-tirar-da-fila",
        Acao::Parar => "tarefa-parar",
        Acao::MandarDeNovo => "tarefa-mandar-de-novo",
        Acao::AprovarEntrega => "tarefa-aprovar-entrega",
        Acao::RodarDeNovo => "tarefa-rodar-de-novo",
        Acao::VoltarAoBacklog => "tarefa-para-o-backlog",
        Acao::Editar => "tarefa-editar",
        Acao::Arquivar => "tarefa-arquivar",
    }
}

/// Quantas linhas da nota da revisão cabem acima dos botões da tarefa aberta; o resto rola por
/// dentro. A nota inteira também está no histórico.
const LINHAS_DA_NOTA_NO_TOPO: f32 = 4.;

/// A nota de uma revisão: o rótulo que diz de quem é o texto, e o texto inteiro, como veio. É
/// texto de um modelo, ou uma frase do servidor: entra na tela como texto puro, e nada nele vira
/// marcação, link ou botão. A nota vazia não é desenhada.
fn desenhar_nota(nota: &NotaDaPassagem) -> Option<gpui::Div> {
    (!nota.texto.trim().is_empty()).then(|| {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .pl_2()
            .border_l_2()
            .border_color(tema::divisoria())
            .child(texto_pequeno(nota.rotulo, tema::texto_secundario()))
            .child(texto_pequeno(nota.texto.clone(), tema::texto()).w_full().min_w_0().whitespace_normal())
    })
}

/// A conta da tarefa, sob os dados: o rótulo e as partes numa linha só, que quebra em vez de
/// cortar, para o custo e os tokens nunca ficarem pela metade.
fn desenhar_conta(partes: Vec<String>) -> gpui::Div {
    texto_pequeno(format!("{ROTULO_DA_CONTA}: {}", partes.join(" · ")), tema::texto_secundario())
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .debug_selector(|| "conta-da-tarefa".into())
}

/// O que a tarefa aberta diz da revisão, entre os dados e os botões: que o juiz está revisando,
/// ou por que ela espera a pessoa, com o que a revisão deixou escrito.
fn desenhar_revisao(revisao: RevisaoNaTela) -> gpui::Div {
    let bloco = div().w_full().min_w_0().flex().flex_col().gap_1().debug_selector(|| "revisao-da-tarefa".into());
    match revisao {
        RevisaoNaTela::AguardaParecer => bloco.child(texto_pequeno(AGUARDA_PARECER, tema::texto_secundario()).whitespace_normal()),
        RevisaoNaTela::BotRevisando { nome_do_bot } => {
            bloco.child(texto_pequeno(frase_do_bot_revisando(nome_do_bot.as_deref()), tema::texto_secundario()).whitespace_normal())
        }
        RevisaoNaTela::EsperaVoce { motivo, nota } => {
            let nota = nota.as_ref().and_then(desenhar_nota).map(|nota| {
                div()
                    .id("nota-da-revisao")
                    .debug_selector(|| "nota-da-revisao".into())
                    .w_full()
                    .min_w_0()
                    .max_h(px((LINHAS_DA_NOTA_NO_TOPO + 1.) * tema::ALTURA_DA_LINHA))
                    .overflow_y_scroll()
                    .child(nota)
            });
            bloco.child(texto_pequeno(motivo, tema::estado_de_aviso()).whitespace_normal()).children(nota)
        }
    }
}

impl Janela {
    // --- A tarefa aberta ------------------------------------------------------------------

    /// O clique no cartão: o painel da tarefa toma o lugar das colunas, e a conversa e o histórico
    /// dela são buscados.
    pub(super) fn abrir_tarefa(&mut self, tarefa_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if sessao.quadro.tarefa(tarefa_id).is_none_or(|tarefa| tarefa.ambiente_id != aberto.ambiente_id) {
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        aberto.arquivadas = None;
        aberto.tarefa = Some(TarefaAberta::nova(abertura, tarefa_id, None));
        sessao.aviso_do_quadro = None;
        let credencial = sessao.credencial.clone();
        cx.notify();
        self.buscar_tarefa_aberta(&credencial, abertura, tarefa_id, cx);
    }

    /// Busca a conversa e o histórico da tarefa que acabou de abrir.
    fn buscar_tarefa_aberta(&mut self, credencial: &Credencial, abertura: u64, tarefa_id: &str, cx: &mut Context<Self>) {
        self.carregar_mensagens_da_tarefa(credencial, abertura, tarefa_id, cx);
        self.carregar_passagens(credencial, abertura, tarefa_id, cx);
    }

    fn carregar_mensagens_da_tarefa(&mut self, credencial: &Credencial, abertura: u64, tarefa_id: &str, cx: &mut Context<Self>) {
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        let (do_caminho, da_tarefa) = (tarefa_id.to_owned(), tarefa_id.to_owned());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_mensagens_da_tarefa(&do_pedido, &do_caminho),
            move |janela, resposta, cx| janela.ao_receber_pagina_da_tarefa(&da_resposta, abertura, &da_tarefa, resposta, cx),
        );
    }

    /// A página mais recente da conversa da tarefa chegou. Vale só para a abertura que a pediu;
    /// daí em diante, as regras são as da conversa do bot: a página entra mensagem por mensagem,
    /// sem desfazer o que o fluxo já trouxe, e só leva ao fim quem acabou de abrir ou já estava lá.
    pub(super) fn ao_receber_pagina_da_tarefa(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        tarefa_id: &str,
        resposta: Result<ListaMensagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        let pagina = match resposta {
            Ok(pagina) => pagina,
            // A recusa do token segue o caminho de todos os pedidos: desfaz o pareamento.
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(_) => {
                aberta.carga_da_conversa = Carga::Falhou;
                cx.notify();
                return;
            }
        };
        aberta.carga_da_conversa = Carga::Pronta;
        // Os pedidos já resolvidos da tarefa vêm com a página dela.
        sessao.aprovacoes.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
        let ultima_antes = aberta.conversa.mensagens.last().cloned();
        aberta.conversa.aplicar_pagina_recente(pagina.mensagens, pagina.tem_mais);
        // Quem veio por um pedido de aprovação vê o cartão dele; senão, a conversa abre no fim.
        let no_pedido =
            aberta.mostrar_pedido.take().is_some_and(|aprovacao_id| aberta.rolar_ate_o_pedido(&sessao.aprovacoes, &aprovacao_id));
        let acabou_de_abrir = std::mem::take(&mut aberta.leitura.abrir_no_fim);
        if no_pedido {
            // A rolagem já foi mandada ao cartão.
        } else if acabou_de_abrir {
            ir_ao_fim(&mut aberta.leitura);
        } else {
            let mudou_o_fim = aberta.conversa.mensagens.last() != ultima_antes.as_ref();
            acompanhar_o_fim(&mut aberta.leitura, mudou_o_fim);
        }
        cx.notify();
    }

    /// Busca a página anterior à mensagem mais antiga da conversa da tarefa que está na tela.
    fn carregar_anteriores_da_tarefa(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let na_tela = match &mut aberto.arquivadas {
            Some(arquivadas) => arquivadas.aberta.as_mut(),
            None => aberto.tarefa.as_mut(),
        };
        let Some(aberta) = na_tela else { return };
        let Some(antes) = aberta.conversa.cursor_das_anteriores() else { return };
        if aberta.carregando_anteriores {
            return;
        }
        aberta.carregando_anteriores = true;
        sessao.aviso_do_quadro = None;
        let (abertura, tarefa_id) = (aberta.abertura, aberta.tarefa_id.clone());
        let (do_pedido, da_resposta, do_caminho) = (sessao.credencial.clone(), sessao.credencial.clone(), tarefa_id.clone());
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| api.listar_mensagens_anteriores_da_tarefa(&do_pedido, &do_caminho, antes),
            move |janela, resposta, cx| janela.ao_receber_anteriores_da_tarefa(&da_resposta, abertura, &tarefa_id, antes, resposta, cx),
        );
    }

    /// A página anterior a `antes` chegou. O que o fluxo trouxe durante o pedido fica como está,
    /// e a leitura continua na mensagem em que a pessoa estava.
    pub(super) fn ao_receber_anteriores_da_tarefa(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        tarefa_id: &str,
        antes: u64,
        resposta: Result<ListaMensagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        aberta.carregando_anteriores = false;
        cx.notify();
        let pagina = match resposta {
            Ok(pagina) => pagina,
            Err(erro) => {
                self.recusa_no_quadro(credencial, None, &erro, cx);
                return;
            }
        };
        sessao.aprovacoes.aplicar_resolvidas(pagina.aprovacoes.unwrap_or_default());
        let onde_estava = aberta.conversa.mensagens.first().map(|primeira| primeira.id.clone());
        let da_tarefa = sessao.aprovacoes.da_tarefa(tarefa_id);
        if aberta.conversa.aplicar_pagina_anterior(antes, pagina.mensagens, pagina.tem_mais)
            && let Some(mensagem_id) = onde_estava
            && let Some(posicao) = posicao_na_conversa(
                &aberta.conversa,
                &da_tarefa,
                FILHOS_ANTES_DA_CONVERSA,
                |item| matches!(item, Item::Mensagem(mensagem) if mensagem.id == mensagem_id),
            )
        {
            // As mensagens novas entram acima; a que estava no alto da lista continua no alto.
            aberta.leitura.rolagem.scroll_to_top_of_item(posicao);
        }
    }

    /// O botão de descer da tarefa aberta: leva a conversa dela ao fim.
    fn descer_na_tarefa(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if let Some(leitura) = aberto.leitura_na_tela() {
            ir_ao_fim(leitura);
            cx.notify();
        }
    }

    /// Busca o histórico da tarefa aberta. Só a resposta do último pedido vale: o de antes pode
    /// chegar depois, sem a passagem que o trouxe.
    fn carregar_passagens(&mut self, credencial: &Credencial, abertura: u64, tarefa_id: &str, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        aberta.pedido_do_historico += 1;
        let pedido = aberta.pedido_do_historico;
        let (do_pedido, da_resposta) = (credencial.clone(), credencial.clone());
        let (do_caminho, da_tarefa) = (tarefa_id.to_owned(), tarefa_id.to_owned());
        self.em_segundo_plano(
            cx,
            move |api| api.listar_passagens(&do_pedido, &do_caminho),
            move |janela, resposta, cx| janela.ao_receber_passagens(&da_resposta, abertura, &da_tarefa, pedido, resposta, cx),
        );
    }

    pub(super) fn ao_receber_passagens(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        tarefa_id: &str,
        pedido: u64,
        resposta: Result<ListaPassagens, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Some(aberta) = tarefa_da_abertura(&mut sessao.lugar, abertura, tarefa_id) else { return };
        if aberta.pedido_do_historico != pedido {
            return;
        }
        match resposta {
            Ok(mut lista) => {
                lista.passagens.sort_by_key(|passagem| passagem.seq);
                aberta.passagens = lista.passagens;
                aberta.carga_do_historico = Carga::Pronta;
            }
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(_) => aberta.carga_do_historico = Carga::Falhou,
        }
        // O histórico fica acima da conversa, na mesma rolagem: quando ele muda de tamanho, quem
        // estava no fim continua no fim.
        acompanhar_o_fim(&mut aberta.leitura, false);
        cx.notify();
    }

    /// A tarefa trocou de coluna por um pedido deste app: se é a que está aberta, o histórico dela
    /// é buscado de novo.
    pub(super) fn buscar_historico_da_tarefa_aberta(&mut self, credencial: &Credencial, tarefa_id: &str, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &sessao.lugar else { return };
        let Some(abertura) = aberto.tarefa.as_ref().filter(|aberta| aberta.tarefa_id == tarefa_id).map(|aberta| aberta.abertura) else {
            return;
        };
        self.carregar_passagens(credencial, abertura, tarefa_id, cx);
    }

    /// "Buscar de novo", na tarefa aberta: pede outra vez o que falhou, a conversa, o histórico ou os dois.
    fn buscar_tarefa_aberta_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let na_tela = match &mut aberto.arquivadas {
            Some(arquivadas) => arquivadas.aberta.as_mut(),
            None => aberto.tarefa.as_mut(),
        };
        let Some(aberta) = na_tela else { return };
        let (conversa, historico) = (aberta.carga_da_conversa == Carga::Falhou, aberta.carga_do_historico == Carga::Falhou);
        if conversa {
            aberta.carga_da_conversa = Carga::Carregando;
        }
        if historico {
            aberta.carga_do_historico = Carga::Carregando;
        }
        let (credencial, abertura, tarefa_id) = (sessao.credencial.clone(), aberta.abertura, aberta.tarefa_id.clone());
        cx.notify();
        if conversa {
            self.carregar_mensagens_da_tarefa(&credencial, abertura, &tarefa_id, cx);
        }
        if historico {
            self.carregar_passagens(&credencial, abertura, &tarefa_id, cx);
        }
    }

    /// Um evento do fluxo, depois de aplicado ao quadro. A tarefa aberta segue os eventos dela: os
    /// de turno entram na conversa, a passagem nova (a troca de coluna, ou a revisão que para na
    /// pessoa sem sair da coluna) pede o histórico de novo, e o aviso de que o app perdeu eventos
    /// refaz as duas buscas, numa abertura nova.
    pub(in crate::janela) fn tarefa_aberta_do_fluxo(
        &mut self,
        credencial: &Credencial,
        evento: &Evento,
        no_quadro: &EfeitoNoQuadro,
        cx: &mut Context<Self>,
    ) {
        self.conferir_tarefa_aberta(credencial, false, cx);
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        // De cada tarefa aberta: a abertura, o id, e se é para buscar a conversa e o histórico.
        let mut buscas = Vec::new();
        for aberta in aberto.abertas() {
            if *evento == Evento::Ressincronizar {
                // O que ainda estava a caminho foi pedido antes do aviso, e não vale mais.
                sessao.aberturas_de_tarefa += 1;
                aberta.abertura = sessao.aberturas_de_tarefa;
                aberta.carregando_anteriores = false;
                buscas.push((aberta.abertura, aberta.tarefa_id.clone(), true, true));
                continue;
            }
            let recarregar = aberta.conversa.aplicar_da_tarefa(&aberta.tarefa_id, evento) == Efeito::Recarregar;
            // Só o que é da conversa desta tarefa mexe nela. Quem lia mais acima continua onde estava.
            if tarefa_do_evento(evento) == Some(aberta.tarefa_id.as_str()) {
                acompanhar_o_fim(&mut aberta.leitura, true);
            }
            let andou = matches!(no_quadro, EfeitoNoQuadro::TarefaAndou(tarefa_id) if *tarefa_id == aberta.tarefa_id);
            if recarregar || andou {
                buscas.push((aberta.abertura, aberta.tarefa_id.clone(), recarregar, andou));
            }
        }
        cx.notify();
        for (abertura, tarefa_id, conversa, historico) in buscas {
            if conversa {
                self.carregar_mensagens_da_tarefa(credencial, abertura, &tarefa_id, cx);
            }
            if historico {
                self.carregar_passagens(credencial, abertura, &tarefa_id, cx);
            }
        }
    }

    /// O quadro mudou. A tarefa aberta pelo cartão que não está mais nele foi arquivada: o painel
    /// dela fecha, e a pessoa volta às colunas. `daqui` diz que foi um pedido deste app que a
    /// arquivou; senão, a pessoa fica sabendo por quê.
    pub(super) fn conferir_tarefa_aberta(&mut self, credencial: &Credencial, daqui: bool, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(tarefa_id) = aberto.tarefa.as_ref().map(|aberta| aberta.tarefa_id.clone()) else { return };
        if sessao.quadro.tarefa(&tarefa_id).is_some() {
            return;
        }
        aberto.tarefa = None;
        sessao.aberturas_de_tarefa += 1;
        // O evento do "Arquivar" deste app pode chegar antes da resposta do pedido: quem arquivou
        // foi a própria pessoa, e não há o que avisar.
        if !daqui && !sessao.quadro.em_curso(&tarefa_id) {
            sessao.aviso_do_quadro = Some(AVISO_DE_TAREFA_ARQUIVADA.into());
        }
        cx.notify();
    }

    /// "Voltar" e Esc, no quadro: fecha a camada de cima, uma por vez. A arquivada aberta volta à
    /// lista de arquivadas; a lista, ao que estava por baixo; a tarefa aberta, às colunas.
    pub(in crate::janela) fn fechar_camada_do_quadro(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        match &mut aberto.arquivadas {
            Some(arquivadas) if arquivadas.aberta.is_some() => arquivadas.aberta = None,
            Some(_) => aberto.arquivadas = None,
            None if aberto.tarefa.is_some() => aberto.tarefa = None,
            None => return,
        }
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = None;
        cx.notify();
    }

    // --- O caminho até a tarefa de um pedido de aprovação ---------------------------------

    /// "Abrir a tarefa", na conversa de um bot que está rodando uma: leva à tarefa aberta, onde
    /// fica o cartão do pedido que ela tiver.
    pub(in crate::janela) fn abrir_tarefa_do_bot(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(bot) = sessao.selecionado.as_ref().and_then(|id| sessao.bots.iter().find(|bot| &bot.id == id)) else { return };
        let Some(tarefa_id) = bot.tarefa_ativa.clone() else { return };
        let pendente = sessao.aprovacoes.da_tarefa(&tarefa_id).into_iter().find(|aprovacao| aprovacao.estado == AprovacaoEstado::Pendente);
        let aprovacao_id = pendente.map(|aprovacao| aprovacao.id.clone());
        let (credencial, bot_id) = (sessao.credencial.clone(), bot.id.clone());
        self.ir_a_tarefa(&credencial, &tarefa_id, aprovacao_id.as_deref(), &bot_id, cx);
    }

    /// Leva a pessoa a uma tarefa: o quadro do ambiente dela, com ela aberta e, se veio por um
    /// pedido de aprovação, com o cartão dele na tela. A tarefa que o app não conhece é buscada
    /// antes; se não vier, a pessoa vai à conversa do bot que a roda.
    pub(in crate::janela) fn ir_a_tarefa(
        &mut self,
        credencial: &Credencial,
        tarefa_id: &str,
        aprovacao_id: Option<&str>,
        bot_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        sessao.aberturas_de_tarefa += 1;
        if sessao.quadro.tarefa(tarefa_id).is_some() {
            self.mostrar_tarefa(credencial, tarefa_id, aprovacao_id, bot_id, cx);
            return;
        }
        let ida = IdaATarefa {
            credencial: credencial.clone(),
            abertura: sessao.aberturas_de_tarefa,
            tarefa_id: tarefa_id.to_owned(),
            aprovacao_id: aprovacao_id.map(str::to_owned),
            bot_id: bot_id.to_owned(),
            revisao: sessao.quadro.revisao_da_tarefa(tarefa_id),
        };
        let (do_pedido, do_caminho) = (credencial.clone(), tarefa_id.to_owned());
        self.em_segundo_plano(
            cx,
            move |api| api.obter_tarefa(&do_pedido, &do_caminho),
            move |janela, resposta, cx| janela.ao_obter_tarefa(&ida, resposta, cx),
        );
    }

    fn ao_obter_tarefa(&mut self, ida: &IdaATarefa, resposta: Result<Tarefa, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&ida.credencial) else { return };
        // A pessoa foi a outro lugar enquanto a tarefa era buscada: fica onde está.
        if sessao.aberturas_de_tarefa != ida.abertura {
            return;
        }
        match resposta {
            Ok(tarefa) => {
                sessao.quadro.aplicar_resposta_da_tarefa(tarefa, ida.revisao);
                cx.notify();
                self.mostrar_tarefa(&ida.credencial, &ida.tarefa_id, ida.aprovacao_id.as_deref(), &ida.bot_id, cx);
            }
            Err(erro) => {
                // A recusa do token desfaz o pareamento; o resto vira aviso, na conversa do bot.
                self.conferir::<()>(&ida.credencial, Err(erro), cx);
                if self.sessao_de(&ida.credencial).is_some() {
                    self.ir_a_conversa_do_bot(&ida.credencial, ida.bot_id.clone(), cx);
                }
            }
        }
    }

    /// Abre o quadro do ambiente da tarefa, com ela aberta. A que o quadro não tem, arquivada ou
    /// de um ambiente que o app não conhece, não tem painel: a pessoa vai à conversa do bot.
    fn mostrar_tarefa(
        &mut self,
        credencial: &Credencial,
        tarefa_id: &str,
        aprovacao_id: Option<&str>,
        bot_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let do_quadro = sessao.quadro.tarefa(tarefa_id).map(|tarefa| tarefa.ambiente_id.clone());
        let Some(ambiente_id) = do_quadro.filter(|ambiente_id| sessao.quadro.ambiente(ambiente_id).is_some()) else {
            self.ir_a_conversa_do_bot(credencial, bot_id.to_owned(), cx);
            return;
        };
        sessao.aviso_do_quadro = None;
        cx.notify();
        // O teclado sai do campo de mensagem, que deixa a tela, e não vai a botão nenhum: quem
        // chega por um aviso não decide com o Enter que já estava apertando.
        if !sessao.com_algo_por_cima() {
            self.foco_pendente = Some(self.foco.clone());
        }
        let Some(sessao) = self.sessao_de(credencial) else { return };
        // A tarefa já está aberta: fica como está, com o que a pessoa já leu, e só o cartão vem para a tela.
        if let Lugar::Quadro(aberto) = &mut sessao.lugar
            && aberto.ambiente_id == ambiente_id
            && let Some(aberta) = aberto.tarefa.as_ref().filter(|aberta| aberta.tarefa_id == tarefa_id)
        {
            if let Some(aprovacao_id) = aprovacao_id {
                aberta.rolar_ate_o_pedido(&sessao.aprovacoes, aprovacao_id);
            }
            aberto.arquivadas = None;
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        let mut aberta = TarefaAberta::nova(abertura, tarefa_id, None);
        aberta.mostrar_pedido = aprovacao_id.map(str::to_owned);
        sessao.lugar =
            Lugar::Quadro(Box::new(QuadroAberto { ambiente_id, tarefa: Some(aberta), arquivadas: None, templates: None, rotinas: None }));
        self.buscar_tarefa_aberta(credencial, abertura, tarefa_id, cx);
    }

    // --- Arquivadas -----------------------------------------------------------------------

    /// "Arquivadas", no cabeçalho do quadro: a lista é buscada a cada abertura.
    pub(super) fn abrir_arquivadas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        // A tela de templates ou a de rotinas a esconderia: quem pediu as arquivadas quer vê-las.
        if sessao.sair_das_telas_do_cabecalho() {
            self.foco_pendente = Some(self.foco.clone());
            cx.notify();
        }
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if aberto.arquivadas.is_some() {
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        aberto.arquivadas = Some(Arquivadas {
            abertura,
            carga: Carga::Carregando,
            tarefas: Vec::new(),
            tem_mais: false,
            carregando_mais: false,
            aviso: None,
            aberta: None,
        });
        sessao.aviso_do_quadro = None;
        let (do_pedido, da_resposta, ambiente_id) = (sessao.credencial.clone(), sessao.credencial.clone(), aberto.ambiente_id.clone());
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| buscar_arquivadas(&api, &do_pedido, &ambiente_id, None),
            move |janela, resposta, cx| janela.ao_listar_arquivadas(&da_resposta, abertura, resposta, cx),
        );
    }

    pub(super) fn ao_listar_arquivadas(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<ListaTarefasArquivadas, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        // A lista de uma abertura que já fechou não entra na que a pessoa abriu depois.
        let Some(arquivadas) = aberto.arquivadas.as_mut().filter(|arquivadas| arquivadas.abertura == abertura) else { return };
        match resposta {
            Ok(pagina) => {
                arquivadas.tarefas = pagina.tarefas;
                arquivadas.tem_mais = pagina.tem_mais;
                arquivadas.carregando_mais = false;
                arquivadas.carga = Carga::Pronta;
                arquivadas.aviso = None;
            }
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(erro) => {
                arquivadas.carga = Carga::Falhou;
                arquivadas.aviso = Some(mensagem_da_recusa(&erro).into());
            }
        }
        cx.notify();
    }

    /// "Carregar mais", no fim da lista de arquivadas: pede a página seguinte a partir da última
    /// tarefa já listada.
    fn carregar_mais_arquivadas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(arquivadas) = aberto.arquivadas.as_mut() else { return };
        if !arquivadas.tem_mais || arquivadas.carregando_mais {
            return;
        }
        let Some(cursor) = cursor_das_arquivadas(&arquivadas.tarefas) else { return };
        arquivadas.carregando_mais = true;
        arquivadas.aviso = None;
        let abertura = arquivadas.abertura;
        let (do_pedido, da_resposta, ambiente_id) = (sessao.credencial.clone(), sessao.credencial.clone(), aberto.ambiente_id.clone());
        cx.notify();
        self.em_segundo_plano(
            cx,
            move |api| buscar_arquivadas(&api, &do_pedido, &ambiente_id, Some(&cursor)),
            move |janela, resposta, cx| janela.ao_carregar_mais_arquivadas(&da_resposta, abertura, resposta, cx),
        );
    }

    fn ao_carregar_mais_arquivadas(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        resposta: Result<ListaTarefasArquivadas, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(arquivadas) = aberto.arquivadas.as_mut().filter(|arquivadas| arquivadas.abertura == abertura) else { return };
        arquivadas.carregando_mais = false;
        match resposta {
            Ok(pagina) => {
                juntar_arquivadas(&mut arquivadas.tarefas, pagina.tarefas);
                arquivadas.tem_mais = pagina.tem_mais;
                arquivadas.aviso = None;
            }
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            Err(erro) => {
                arquivadas.aviso = Some(mensagem_da_recusa(&erro).into());
            }
        }
        cx.notify();
    }

    /// O clique numa arquivada da lista: a tarefa abre por cima da lista, sem botão de ação.
    fn abrir_arquivada(&mut self, tarefa_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(arquivadas) = &mut aberto.arquivadas else { return };
        let Some(tarefa) = arquivadas.tarefas.iter().find(|tarefa| tarefa.id == tarefa_id).cloned() else { return };
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        arquivadas.aberta = Some(TarefaAberta::nova(abertura, tarefa_id, Some(tarefa)));
        let credencial = sessao.credencial.clone();
        cx.notify();
        self.buscar_tarefa_aberta(&credencial, abertura, tarefa_id, cx);
    }

    /// "Fechar", na lista de arquivadas: volta ao que estava por baixo dela.
    fn fechar_arquivadas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if aberto.arquivadas.take().is_some() {
            sessao.aberturas_de_tarefa += 1;
            cx.notify();
        }
    }

    // --- Desenho da tarefa aberta e das arquivadas ------------------------------------------

    /// Um botão de ação da tarefa aberta. Com um pedido a caminho sobre ela, fica apagado e não
    /// responde; depois do aceite de parar, diz "Parando…" até ela sair de Rodando.
    fn desenhar_acao_da_tarefa(sessao: &SessaoAberta, tarefa: &Tarefa, acao: Acao, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let parando = acao == Acao::Parar && sessao.quadro.parando(&tarefa.id);
        let espera = parando || sessao.quadro.em_curso(&tarefa.id) || (acao == Acao::AprovarEntrega && !sessao.entrega_a_vista(tarefa));
        let seletor = seletor_da_acao(acao);
        let base =
            botao(seletor, if parando { "Parando…" } else { acao.rotulo() }, false).flex_none().debug_selector(move || seletor.into());
        if espera {
            base.text_color(tema::texto_apagado()).cursor_default()
        } else {
            let tarefa_id = tarefa.id.clone();
            let tentativa = tarefa.tentativas;
            base.on_click(cx.listener(move |janela, _, _, cx| {
                let Tela::Sessao(atual) = &janela.tela else { return };
                if atual.quadro.tarefa(&tarefa_id).is_some_and(|t| t.tentativas == tentativa) {
                    janela.agir_na_tarefa(&tarefa_id, acao, cx);
                }
            }))
        }
    }

    /// A tarefa aberta, no lugar das colunas: o que ela é, os botões da coluna dela e, rolando
    /// juntos, a descrição, o histórico e a conversa, com os pedidos de aprovação no meio.
    pub(super) fn desenhar_tarefa_aberta(
        &self,
        sessao: &SessaoAberta,
        aberta: &TarefaAberta,
        descendo: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let voltar = botao("voltar-ao-quadro", "Voltar", false)
            .flex_none()
            .debug_selector(|| "voltar-ao-quadro".into())
            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_camada_do_quadro(cx)));
        let painel = div().flex_1().min_h_0().flex().flex_col().debug_selector(|| "tarefa-aberta".into());
        // A arquivada vem da lista de arquivadas; a outra, do quadro, que a mantém em dia.
        let Some(tarefa) = aberta.arquivada.as_ref().or_else(|| sessao.quadro.tarefa(&aberta.tarefa_id)) else {
            return painel.child(div().p_3().flex().child(voltar));
        };
        let bot = sessao.bots.iter().find(|bot| bot.id == tarefa.bot_id);
        let nome_do_bot = bot.map(|bot| bot.nome.as_str());
        let cor_do_bot = bot.map(cor_de).unwrap_or_else(|| tema::cor_de_bot(cor_automatica(&tarefa.bot_id)));
        let cartao = sessao.quadro.cartao(tarefa, nome_do_bot, &sessao.aprovacoes);
        let onde = match tarefa.arquivada_em {
            Some(_) => format!("{} · arquivada", rotulo_da_coluna(tarefa.coluna)),
            None => rotulo_da_coluna(tarefa.coluna).to_owned(),
        };
        let selo = cartao
            .selo
            .map(|selo| texto_pequeno(selo.rotulo().to_owned(), cor_do_selo(&selo)).flex_none().debug_selector(|| "selo-da-tarefa".into()));
        let mut dados = vec![cartao.de_quem];
        dados.extend(dados_da_tarefa(tarefa));
        let conta = conta_da_tarefa(tarefa).map(desenhar_conta);
        let revisao = revisao_na_tela_com_revisor(tarefa, &aberta.passagens, &sessao.bots).map(desenhar_revisao);
        // A arquivada e a tarefa que espera o juiz em Revisão não têm ação nenhuma.
        let acoes = sessao.quadro.acoes(tarefa);
        let botoes = (!acoes.is_empty()).then(|| {
            div().flex().flex_wrap().gap_2().children(acoes.into_iter().map(|acao| Self::desenhar_acao_da_tarefa(sessao, tarefa, acao, cx)))
        });
        let topo = div()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(tema::divisoria())
            .child(
                div().flex().items_center().gap_3().child(voltar).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(tema::texto_forte())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .debug_selector(|| "titulo-da-tarefa".into())
                        .child(cartao.titulo),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(texto_pequeno(onde, tema::texto_forte()).flex_none())
                    .children(selo)
                    .child(texto_pequeno(dados.join(" · "), tema::texto_secundario()).flex_1().min_w_0().truncate()),
            )
            .children(conta)
            .children(revisao)
            .children(botoes);

        // A descrição, até seis linhas, e depois rola por dentro.
        let descricao = (!tarefa.descricao.is_empty()).then(|| {
            div()
                .id("descricao-da-tarefa")
                .w_full()
                .min_w_0()
                .max_h(px(6. * tema::ALTURA_DA_LINHA))
                .overflow_y_scroll()
                .whitespace_normal()
                .text_color(tema::texto())
                .child(tarefa.descricao.clone())
        });
        let sem_historico = match aberta.carga_do_historico {
            Carga::Carregando if aberta.passagens.is_empty() => Some("Buscando o histórico…"),
            Carga::Falhou => Some("Não foi possível buscar o histórico."),
            Carga::Carregando | Carga::Pronta => None,
        };
        let historico = div()
            .flex()
            .flex_col()
            .debug_selector(|| "historico-da-tarefa".into())
            .child(rotulo_do_campo("Histórico"))
            .children(aberta.passagens.iter().map(|passagem| {
                let da_passagem = linha_da_passagem(passagem);
                let nota = da_passagem.nota.as_ref().and_then(desenhar_nota);
                div().w_full().min_w_0().flex().flex_col().child(texto_pequeno(da_passagem.linha, tema::texto())).children(nota)
            }))
            .children(sem_historico.map(|texto| texto_pequeno(texto, tema::texto_apagado())));
        let da_tarefa = sessao.aprovacoes.da_tarefa(&aberta.tarefa_id);
        let itens = intercalar(&aberta.conversa.mensagens, &da_tarefa);
        let sem_conversa = itens.is_empty().then_some(match aberta.carga_da_conversa {
            Carga::Carregando => "Buscando a conversa…",
            Carga::Pronta => "Esta tarefa ainda não rodou.",
            Carga::Falhou => "Não foi possível buscar a conversa.",
        });
        let sobre = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .children(descricao)
            .child(historico)
            .child(rotulo_do_campo("Conversa"))
            .children(sem_conversa.map(|texto| texto_pequeno(texto, tema::texto_apagado())));

        // Quem fala na conversa da tarefa é o bot dela; quem pede é a tarefa, não a pessoa.
        let nome = nome_do_bot.unwrap_or("Bot");
        let itens: Vec<gpui::Div> = itens
            .iter()
            .enumerate()
            .map(|(indice, item)| match item {
                Item::Mensagem(mensagem) => Self::desenhar_mensagem(mensagem, nome, cor_do_bot, "Tarefa", &da_tarefa),
                Item::Aprovacao(aprovacao) => self.desenhar_aprovacao(sessao, aprovacao, indice, cx),
            })
            .collect();
        let anteriores = aberta.conversa.tem_mais.then(|| {
            div().w_full().flex_none().flex().justify_center().child(
                botao(
                    "tarefa-carregar-anteriores",
                    if aberta.carregando_anteriores { "Carregando…" } else { "Carregar mensagens anteriores" },
                    false,
                )
                .debug_selector(|| "tarefa-carregar-anteriores".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.carregar_anteriores_da_tarefa(cx))),
            )
        });
        // Quem lê mais acima volta ao fim por aqui; o rótulo diz se chegou algo enquanto isso.
        let descer = (!descendo && !no_fim(&aberta.leitura.rolagem)).then(|| {
            let rotulo = if aberta.leitura.novidade_abaixo { "Novas mensagens" } else { "Ir para o fim" };
            div().absolute().bottom_3().right_6().child(
                botao("tarefa-descer", rotulo, aberta.leitura.novidade_abaixo)
                    .debug_selector(|| "tarefa-descer".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.descer_na_tarefa(cx))),
            )
        });
        // Uma busca da tarefa falhou: a pessoa sabe e pode pedir de novo.
        let falhou = aberta.carga_da_conversa == Carga::Falhou || aberta.carga_do_historico == Carga::Falhou;
        let sem_tudo = falhou.then(|| {
            div()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .gap_3()
                .border_t_1()
                .border_color(tema::divisoria())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(tema::estado_de_aviso())
                        .debug_selector(|| "tarefa-sem-tudo".into())
                        .child("Não foi possível buscar tudo desta tarefa."),
                )
                .child(
                    botao("tarefa-buscar-de-novo", "Buscar de novo", false)
                        .flex_none()
                        .debug_selector(|| "tarefa-buscar-de-novo".into())
                        .on_click(cx.listener(|janela, _, _, cx| janela.buscar_tarefa_aberta_de_novo(cx))),
                )
        });
        painel
            .child(topo)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("conversa-da-tarefa")
                            .debug_selector(|| "conversa-da-tarefa".into())
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&aberta.leitura.rolagem)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2()
                            // A ordem dos filhos é a que `posicao_na_conversa` conta, com
                            // `FILHOS_ANTES_DA_CONVERSA` blocos antes dela.
                            .child(sobre)
                            .children(anteriores)
                            .children(itens),
                    )
                    .children(descer),
            )
            .children(sem_tudo)
    }

    /// A lista de arquivadas do ambiente, só de leitura: o título, de quem é e como acabou.
    pub(super) fn desenhar_arquivadas(sessao: &SessaoAberta, arquivadas: &Arquivadas, cx: &mut Context<Self>) -> gpui::Div {
        let linhas: Vec<_> = arquivadas
            .tarefas
            .iter()
            .enumerate()
            .map(|(indice, tarefa)| {
                let nome_do_bot = sessao.bots.iter().find(|bot| bot.id == tarefa.bot_id).map(|bot| bot.nome.as_str());
                let cartao = sessao.quadro.cartao(tarefa, nome_do_bot, &sessao.aprovacoes);
                let como_acabou = match &cartao.selo {
                    Some(selo) => format!("{} · {}", rotulo_da_coluna(tarefa.coluna), selo.rotulo()),
                    None => rotulo_da_coluna(tarefa.coluna).to_owned(),
                };
                let tarefa_id = tarefa.id.clone();
                div()
                    .id(("arquivada", indice))
                    .debug_selector(move || format!("arquivada-{indice}"))
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|estilo| estilo.bg(tema::sob_o_mouse()))
                    .child(div().flex_1().min_w_0().truncate().text_color(tema::texto_forte()).child(cartao.titulo))
                    .child(texto_pequeno(cartao.de_quem, tema::texto_secundario()).flex_none().max_w(px(220.)).truncate())
                    .child(texto_pequeno(como_acabou, tema::texto_secundario()).flex_none())
                    .on_click(cx.listener(move |janela, _, _, cx| janela.abrir_arquivada(&tarefa_id, cx)))
            })
            .collect();
        let sem_lista = match arquivadas.carga {
            Carga::Carregando => Some("Buscando as arquivadas…"),
            Carga::Pronta if linhas.is_empty() => Some("Nenhuma tarefa arquivada neste ambiente."),
            Carga::Pronta | Carga::Falhou => None,
        };
        let falha = arquivadas.aviso.clone().map(|texto| {
            div().px_4().pb_2().text_color(tema::estado_de_erro()).debug_selector(|| "arquivadas-sem-lista".into()).child(texto)
        });
        let carregar_mais = arquivadas.tem_mais.then(|| {
            let rotulo = if arquivadas.carregando_mais { "Carregando…" } else { "Carregar mais" };
            div().w_full().flex_none().pt_2().flex().justify_center().child(
                botao("carregar-mais-arquivadas", rotulo, false)
                    .debug_selector(|| "carregar-mais-arquivadas".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.carregar_mais_arquivadas(cx))),
            )
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "arquivadas".into())
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tema::texto_forte())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Arquivadas"),
                    )
                    .child(
                        botao("fechar-arquivadas", "Fechar", false)
                            .flex_none()
                            .debug_selector(|| "fechar-arquivadas".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_arquivadas(cx))),
                    ),
            )
            .children(sem_lista.map(|texto| texto_pequeno(texto, tema::texto_secundario()).px_4().pb_2()))
            .children(falha)
            .child(
                div()
                    .id("lista-de-arquivadas")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(linhas)
                    .children(carregar_mais),
            )
    }
}
