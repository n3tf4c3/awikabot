//! Canal do ambiente. Os pedidos vivem na mesma pasta e a execução fica na esteira.
//! Só a pessoa confirma uma sequência. A sugestão do líder preenche o campo de menções.

use awikabot_cliente::api::{Api, Credencial, ErroApi};
use awikabot_cliente::canal::{CompositorDoCanal, alternar_membro, entrega, estado_da_etapa, recusa_do_canal};
use awikabot_cliente::catalogo::motor_decide;
use awikabot_cliente::contrato::{
    Canal, ConfiguracaoDoCanal, ConsultaAoLider, Delegacao, EnvioAoCanal, Evento, NovoFluxoDoCanal, ParadaDoCanal, PedidoDoCanal,
    PerfilProfissional, RepasseDoCanal, SugestaoDoCanal, TrechoMemoria, limites,
};
use awikabot_cliente::pendencias::Destino;
use gpui::{Context, Entity, SharedString, div, prelude::*};

use super::super::{Janela, SessaoAberta, Tela, botao, cor_de, rotulo_do_campo, texto_pequeno};
use super::Lugar;
use super::formularios::opcao_da_lista;
use crate::campo::CampoDeTexto;
use crate::tema;

#[derive(Default)]
enum Painel {
    #[default]
    Conversa,
    Equipe(ConfiguracaoDoCanal),
    Salvar {
        pedido_id: String,
        tarefa_id: String,
    },
    Repassar {
        pedido_id: String,
        tarefa_id: String,
    },
}

pub(in crate::janela) struct TelaDoCanal {
    abertura: u64,
    rodada: u64,
    pub(super) dados: Option<Canal>,
    painel: Painel,
    texto: Entity<CampoDeTexto>,
    nome_fluxo: Entity<CampoDeTexto>,
    pub(super) compositor: CompositorDoCanal,
    procurar_funcao: Option<&'static str>,
    trechos: Vec<(TrechoMemoria, String)>,
    ocupado: Option<&'static str>,
    lendo: bool,
    atualizar_depois: bool,
    aviso: Option<String>,
}

impl TelaDoCanal {
    #[cfg(test)]
    pub(super) fn pronta(&self) -> bool {
        !self.lendo && self.ocupado.is_none()
    }

    pub(in crate::janela) fn campo(&self) -> Option<&Entity<CampoDeTexto>> {
        match self.painel {
            Painel::Conversa if self.dados.as_ref().is_some_and(|canal| !canal.membros.is_empty()) => Some(&self.texto),
            Painel::Salvar { .. } => Some(&self.nome_fluxo),
            _ => None,
        }
    }
}

enum Acao {
    Atualizar,
    Configurar(ConfiguracaoDoCanal),
    Sugerir(ConsultaAoLider),
    Distribuir(Delegacao),
    Memoria(String, String),
    Enviar(EnvioAoCanal),
    Repassar(RepasseDoCanal),
    Salvar(NovoFluxoDoCanal),
    Parar(ParadaDoCanal),
}

enum Retorno {
    Foto(Canal),
    Memoria(PerfilProfissional),
    Sugestao(SugestaoDoCanal),
}

impl Acao {
    fn executar(&self, api: Api, credencial: &Credencial, ambiente: &str) -> Result<Retorno, ErroApi> {
        match self {
            Self::Atualizar => api.canal(credencial, ambiente),
            Self::Configurar(equipe) => api.configurar_canal(credencial, ambiente, equipe),
            Self::Sugerir(pedido) => return api.consultar_lider(credencial, ambiente, pedido).map(Retorno::Sugestao),
            Self::Distribuir(d) => return api.distribuir(credencial, ambiente, d).map(Retorno::Sugestao),
            Self::Memoria(id, _) => return api.perfil(credencial, id).map(Retorno::Memoria),
            Self::Enviar(pedido) => api.enviar_ao_canal(credencial, ambiente, pedido),
            Self::Repassar(repasse) => api.repassar_no_canal(credencial, ambiente, repasse),
            Self::Salvar(fluxo) => api.salvar_fluxo_do_canal(credencial, ambiente, fluxo),
            Self::Parar(parada) => api.parar_no_canal(credencial, ambiente, parada),
        }
        .map(Retorno::Foto)
    }
}

impl SessaoAberta {
    pub(in crate::janela) fn tela_do_canal(&self) -> Option<&TelaDoCanal> {
        let Lugar::Quadro(aberto) = &self.lugar else { return None };
        aberto.canal.as_ref()
    }

    pub(super) fn sair_da_tela_do_canal(&mut self) -> bool {
        let Lugar::Quadro(aberto) = &mut self.lugar else { return false };
        if aberto.canal.take().is_none() {
            return false;
        }
        self.aberturas_de_tarefa += 1;
        self.aviso_do_quadro = None;
        true
    }
}

impl Janela {
    pub(super) fn abrir_canal(&mut self, cx: &mut Context<Self>) {
        self.iniciar_canal(None, cx);
    }

    pub(in crate::janela) fn abrir_canal_da_conversa(&mut self, texto: String, funcao: &'static str, cx: &mut Context<Self>) {
        self.iniciar_canal(Some((texto, funcao)), cx);
    }

    fn iniciar_canal(&mut self, da_conversa: Option<(String, &'static str)>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.tela_do_canal().is_some() {
            return;
        }
        sessao.sair_das_telas_do_cabecalho();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = None;
        let texto =
            cx.new(|cx| CampoDeTexto::area("Descreva a entrega e o papel de cada bot", limites::PEDIDO_DO_CANAL, (2, 6), false, cx));
        let procurar_funcao = da_conversa.map(|(pedido, funcao)| {
            texto.update(cx, |campo, cx| campo.definir(&pedido, cx));
            funcao
        });
        aberto.canal = Some(TelaDoCanal {
            abertura: sessao.aberturas_de_tarefa,
            rodada: 0,
            dados: None,
            painel: Painel::Conversa,
            texto,
            procurar_funcao,
            nome_fluxo: cx.new(|cx| CampoDeTexto::new("Nome do fluxo", limites::NOME_FLUXO_DO_CANAL, cx)),
            compositor: CompositorDoCanal::default(),
            trechos: Vec::new(),
            ocupado: None,
            lendo: false,
            atualizar_depois: false,
            aviso: None,
        });
        self.foco_pendente = Some(self.foco.clone());
        self.pedir_no_canal(Acao::Atualizar, cx);
    }

    pub(in crate::janela) fn fechar_canal(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if sessao.sair_da_tela_do_canal() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
            cx.notify();
        }
    }

    pub(in crate::janela) fn fechar_camada_do_canal(&mut self, cx: &mut Context<Self>) {
        let Some(tela) = self.canal_mut() else { return };
        if matches!(tela.painel, Painel::Conversa) || tela.dados.as_ref().is_none_or(|foto| foto.membros.is_empty()) {
            self.fechar_canal(cx);
        } else {
            self.mostrar_no_canal(Painel::Conversa, cx);
        }
    }

    fn canal_mut(&mut self) -> Option<&mut TelaDoCanal> {
        let Tela::Sessao(sessao) = &mut self.tela else { return None };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return None };
        aberto.canal.as_mut()
    }

    fn focar_canal(&mut self, cx: &mut Context<Self>) {
        if let Tela::Sessao(sessao) = &self.tela
            && sessao.pendencias.is_none()
            && sessao.motores.is_none()
            && sessao.formulario.is_none()
        {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
        }
    }

    fn mostrar_no_canal(&mut self, painel: Painel, cx: &mut Context<Self>) {
        let Some(tela) = self.canal_mut() else { return };
        if tela.ocupado.is_some() {
            return;
        }
        tela.aviso = None;
        tela.trechos.clear();
        tela.painel = painel;
        tela.nome_fluxo.update(cx, |nome, cx| nome.definir("", cx));
        self.focar_canal(cx);
        cx.notify();
    }

    fn editar_canal(&mut self, cx: &mut Context<Self>, editar: impl FnOnce(&mut TelaDoCanal) -> Result<(), String>) {
        let Some(tela) = self.canal_mut() else { return };
        if tela.ocupado.is_none() {
            let anterior = tela.compositor.ordem.clone();
            tela.aviso = editar(tela).err();
            if tela.compositor.ordem != anterior {
                tela.trechos.clear();
                tela.compositor.compartilhar = None;
            }
            self.focar_canal(cx);
            cx.notify();
        }
    }

    /// Uma única foto de cada vez. Se enquanto ela viaja chegar outro evento, repetir a leitura.
    pub(in crate::janela) fn canal_do_fluxo(&mut self, evento: &Evento, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Lugar::Quadro(aberto) = &sessao.lugar else { return };
        if aberto.canal.is_some()
            && (matches!(evento, Evento::Ressincronizar)
                || matches!(evento, Evento::TarefaSalva { tarefa } if tarefa.ambiente_id == aberto.ambiente_id))
        {
            self.pedir_no_canal(Acao::Atualizar, cx);
        }
    }

    fn pedir_no_canal(&mut self, acao: Acao, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(tela) = aberto.canal.as_mut() else { return };
        if tela.ocupado.is_some() || (tela.lendo && matches!(acao, Acao::Atualizar)) {
            tela.atualizar_depois |= matches!(acao, Acao::Atualizar);
            return;
        }
        // A atualização automática não pode engolir o clique da pessoa. Uma ação que passar
        // à frente dela invalida a foto em curso e pede outra ao fim.
        tela.atualizar_depois |= tela.lendo;
        tela.lendo = matches!(acao, Acao::Atualizar);
        tela.rodada += 1;
        let rodada = tela.rodada;
        let abertura = tela.abertura;
        let credencial = sessao.credencial.clone();
        let ambiente = aberto.ambiente_id.clone();
        tela.ocupado = match acao {
            Acao::Atualizar => None,
            Acao::Sugerir(_) => Some("Consultando o líder…"),
            Acao::Distribuir(_) => Some("Buscando responsáveis…"),
            Acao::Memoria(..) => Some("Consultando a memória…"),
            Acao::Enviar(_) => Some("Enviando…"),
            Acao::Repassar(_) => Some("Repassando…"),
            Acao::Parar(_) => Some("Parando…"),
            Acao::Configurar(_) | Acao::Salvar(_) => Some("Salvando…"),
        };
        self.em_segundo_plano(
            cx,
            move |api| {
                let resposta = acao.executar(api, &credencial, &ambiente);
                (credencial, acao, resposta)
            },
            move |janela, (credencial, acao, resposta), cx| janela.resposta_do_canal(&credencial, abertura, rodada, acao, resposta, cx),
        );
        cx.notify();
    }

    fn resposta_do_canal(
        &mut self,
        credencial: &Credencial,
        abertura: u64,
        rodada: u64,
        acao: Acao,
        resposta: Result<Retorno, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        if matches!(resposta, Err(ErroApi::NaoAutenticado)) {
            self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        if self.sessao_de(credencial).is_none() {
            return;
        }
        let Some(tela) = self.canal_mut().filter(|tela| tela.abertura == abertura && tela.rodada == rodada) else { return };
        tela.ocupado = None;
        tela.lendo = false;
        let recarregar = std::mem::take(&mut tela.atualizar_depois);
        let inicial = tela.dados.is_none();
        let mut foco = false;
        let mut consultar = None;
        match resposta {
            Err(erro) => {
                if matches!(&erro,ErroApi::Servidor{codigo,..} if codigo=="memoria_indisponivel") {
                    tela.compositor.compartilhar = None;
                    tela.trechos.clear();
                }
                tela.aviso = Some(recusa_do_canal(&erro));
            }
            Ok(Retorno::Memoria(perfil)) => {
                if let Acao::Memoria(origem, destino) = acao
                    && tela.compositor.ordem.ends_with(&[origem.clone(), destino.clone()])
                {
                    tela.trechos = awikabot_cliente::profissao::linhas_para_revisao(&perfil, &origem, &destino);
                    tela.aviso =
                        tela.trechos.is_empty().then(|| format!("A memória não tem linhas de até {} caracteres.", limites::TRECHO_MEMORIA));
                }
            }
            Ok(Retorno::Sugestao(plano)) => {
                tela.trechos.clear();
                if let Acao::Distribuir(d) = &acao
                    && let Some(foto) = &tela.dados
                    && tela.compositor.ordem == d.inicio.as_slice()
                {
                    tela.aviso = tela.compositor.escolher(foto, plano.ordem).err();
                    if tela.aviso.is_none() {
                        tela.compositor.funcao_inicial = d.funcao.clone();
                    }
                } else if let Acao::Sugerir(consulta) = acao
                    && let Some(dados) = &tela.dados
                {
                    tela.aviso = if tela.texto.read(cx).texto().trim() == consulta.texto {
                        tela.compositor.escolher(dados, plano.ordem).err()
                    } else {
                        Some("O pedido mudou. Consulte o líder de novo para usar o texto atual.".into())
                    };
                }
            }
            Ok(Retorno::Foto(foto)) => {
                if !matches!(acao, Acao::Atualizar) || inicial {
                    tela.aviso = None;
                    tela.painel = Painel::Conversa;
                    foco = true;
                }
                if let Acao::Enviar(envio) = acao {
                    // O texto que a pessoa começou a digitar no meio do envio fica para o próximo.
                    if tela.texto.read(cx).texto().trim() == envio.texto {
                        tela.texto.update(cx, |texto, cx| texto.definir("", cx));
                    }
                    tela.compositor = CompositorDoCanal::default();
                }
                if tela.compositor.ordem.is_empty() || !foto.inclui_todos(&tela.compositor.ordem) {
                    tela.trechos.clear();
                }
                if foto.membros.is_empty() {
                    tela.compositor = CompositorDoCanal::default();
                    if !matches!(tela.painel, Painel::Equipe(_)) {
                        tela.painel = Painel::Equipe(ConfiguracaoDoCanal { membros: vec![], lider_id: None });
                    }
                } else if !foto.inclui_todos(&tela.compositor.ordem) {
                    tela.compositor = CompositorDoCanal::default();
                    tela.aviso = Some("A equipe mudou. Selecione os membros para este pedido de novo.".into());
                } else if let Some(funcao) = tela.procurar_funcao.take() {
                    consultar = Some(Delegacao { inicio: None, funcao: Some(funcao.into()) });
                }
                tela.dados = Some(foto);
            }
        }
        if foco {
            self.focar_canal(cx)
        }
        if let Some(delegacao) = consultar {
            if recarregar && let Some(tela) = self.canal_mut() {
                tela.atualizar_depois = true;
            }
            self.pedir_no_canal(Acao::Distribuir(delegacao), cx);
        } else if recarregar {
            self.pedir_no_canal(Acao::Atualizar, cx)
        }
        cx.notify();
    }

    fn compor_no_canal(&mut self, sugerir: bool, cx: &mut Context<Self>) {
        let Some(tela) = self.canal_mut() else { return };
        if tela.ocupado.is_some() {
            return;
        }
        let texto = tela.texto.read(cx).texto().trim().to_owned();
        let pedido = if sugerir {
            if texto.is_empty() {
                tela.aviso = Some("Descreva o pedido para consultar o líder.".into());
                cx.notify();
                return;
            }
            Acao::Sugerir(ConsultaAoLider { texto })
        } else {
            match tela.compositor.preparar(&texto) {
                Ok(envio) => Acao::Enviar(envio),
                Err(aviso) => {
                    tela.aviso = Some(aviso);
                    cx.notify();
                    return;
                }
            }
        };
        self.pedir_no_canal(pedido, cx);
    }
}

// --- Desenho --------------------------------------------------------------------------

fn nome(sessao: &SessaoAberta, id: &str) -> String {
    sessao.bots.iter().find(|bot| bot.id == id).map_or_else(
        || "Bot indisponível".into(),
        |bot| {
            bot.especialidade.as_ref().map_or_else(|| format!("@{}", bot.nome), |p| format!("{} @{} · {}", p.emblema, bot.nome, p.titulo))
        },
    )
}

fn sequencia(sessao: &SessaoAberta, ordem: &[String]) -> String {
    ordem.iter().map(|id| nome(sessao, id)).collect::<Vec<_>>().join("  →  ")
}

fn linha() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn bloco() -> gpui::Div {
    div().flex_none().min_w_0().flex().flex_col().gap_2().p_3().rounded_lg().border_1().border_color(tema::divisoria()).bg(tema::painel())
}

fn titulo(texto: impl Into<SharedString>) -> gpui::Div {
    div().min_w_0().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(texto.into())
}

impl Janela {
    pub(super) fn desenhar_canal(sessao: &SessaoAberta, tela: &TelaDoCanal, cx: &mut Context<Self>) -> gpui::Div {
        let ambiente = sessao.ambiente_aberto().and_then(|id| sessao.quadro.ambiente(id)).map_or("", |a| &a.nome);
        let equipe = tela.dados.as_ref().filter(|c| !c.membros.is_empty() && matches!(tela.painel, Painel::Conversa)).map(|canal| {
            let equipe = ConfiguracaoDoCanal { membros: canal.membros.clone(), lider_id: canal.lider_id.clone() };
            botao("equipe-canal", "Equipe", false)
                .debug_selector(|| "equipe-canal".into())
                .on_click(cx.listener(move |j, _, _, cx| j.mostrar_no_canal(Painel::Equipe(equipe.clone()), cx)))
        });
        let topo = div()
            .px_4()
            .py_3()
            .flex()
            .items_center()
            .gap_2()
            .child(titulo(format!("# {ambiente}")).flex_1().truncate())
            .children(tela.ocupado.or(tela.lendo.then_some("Atualizando…")).map(|texto| texto_pequeno(texto, tema::texto_secundario())))
            .children(equipe)
            .child(botao("atualizar-canal", "Atualizar", false).debug_selector(|| "atualizar-canal".into()).on_click(cx.listener(
                |j, _, _, cx| {
                    if let Some(tela) = j.canal_mut() {
                        tela.aviso = None;
                    }
                    j.pedir_no_canal(Acao::Atualizar, cx);
                },
            )))
            .child(
                botao("fechar-canal", "Fechar", false)
                    .debug_selector(|| "fechar-canal".into())
                    .on_click(cx.listener(|j, _, _, cx| j.fechar_canal(cx))),
            );
        let conteudo = tela.dados.as_ref().map(|foto| {
            let (id, corpo) = match &tela.painel {
                Painel::Conversa => ("conversa-canal", Self::conversa_do_canal(sessao, tela, foto, cx)),
                Painel::Equipe(edicao) => ("membros-canal", Self::equipe_do_canal(sessao, edicao, foto, cx)),
                Painel::Salvar { pedido_id, tarefa_id } => ("salvar-canal", Self::salvar_fluxo(tela, pedido_id, tarefa_id, cx)),
                Painel::Repassar { pedido_id, tarefa_id } => {
                    ("repassar-canal", Self::repassar_entrega(sessao, foto, pedido_id, tarefa_id, cx))
                }
            };
            div().id(id).flex_1().min_h_0().px_4().pb_4().overflow_y_scroll().child(corpo)
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "tela-canal".into())
            .child(topo)
            .children(tela.aviso.as_ref().map(|aviso| {
                texto_pequeno(aviso.clone(), tema::estado_de_aviso())
                    .whitespace_normal()
                    .px_4()
                    .pb_2()
                    .debug_selector(|| "aviso-canal".into())
            }))
            .children(conteudo)
    }

    fn voltar_ao_canal(cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        botao("voltar-canal", "Voltar", false)
            .debug_selector(|| "voltar-canal".into())
            .on_click(cx.listener(|j, _, _, cx| j.fechar_camada_do_canal(cx)))
    }

    fn equipe_do_canal(sessao: &SessaoAberta, edicao: &ConfiguracaoDoCanal, foto: &Canal, cx: &mut Context<Self>) -> gpui::Div {
        let membros = sessao
            .bots
            .iter()
            .enumerate()
            .map(|(i, bot)| {
                let id = bot.id.clone();
                opcao_da_lista(("membro", i), format!("membro-{i}"), format!("@{}", bot.nome), edicao.membros.contains(&id)).on_click(
                    cx.listener(move |j, _, _, cx| {
                        j.editar_canal(cx, |tela| {
                            if let Painel::Equipe(equipe) = &mut tela.painel {
                                alternar_membro(equipe, &id)?
                            }
                            Ok(())
                        })
                    }),
                )
            })
            .collect::<Vec<_>>();
        let lideres = sessao
            .bots
            .iter()
            .filter(|bot| edicao.membros.contains(&bot.id) && motor_decide(sessao.catalogo.as_ref(), &bot.motor))
            .enumerate()
            .map(|(i, bot)| {
                let id = bot.id.clone();
                opcao_da_lista(("lider", i), format!("lider-{i}"), bot.nome.clone(), edicao.lider_id.as_ref() == Some(&id)).on_click(
                    cx.listener(move |j, _, _, cx| {
                        j.editar_canal(cx, |tela| {
                            if let Painel::Equipe(equipe) = &mut tela.painel {
                                equipe.lider_id = Some(id.clone())
                            }
                            Ok(())
                        })
                    }),
                )
            })
            .collect::<Vec<_>>();
        let manual =
            opcao_da_lista("sem-lider", "sem-lider".into(), "Sem líder", edicao.lider_id.is_none()).on_click(cx.listener(|j, _, _, cx| {
                j.editar_canal(cx, |tela| {
                    if let Painel::Equipe(equipe) = &mut tela.painel {
                        equipe.lider_id = None
                    }
                    Ok(())
                })
            }));
        let salvar =
            botao("salvar-equipe", "Salvar equipe", true).debug_selector(|| "salvar-equipe".into()).on_click(cx.listener(|j, _, _, cx| {
                let Some(tela) = j.canal_mut() else { return };
                let Painel::Equipe(equipe) = &tela.painel else { return };
                if equipe.membros.is_empty() {
                    tela.aviso = Some("Escolha pelo menos um membro.".into());
                    cx.notify();
                    return;
                }
                let acao = Acao::Configurar(equipe.clone());
                j.pedir_no_canal(acao, cx);
            }));
        bloco()
            .child(titulo("Equipe do canal"))
            .child(
                texto_pequeno(
                    format!("Escolha até {} bots. Os arquivos ficam na pasta compartilhada deste ambiente.", limites::MEMBROS_DO_CANAL),
                    tema::texto_secundario(),
                )
                .whitespace_normal(),
            )
            .children(membros.is_empty().then(|| texto_pequeno("Crie um bot pela barra lateral para começar.", tema::estado_de_aviso())))
            .child(linha().children(membros))
            .child(rotulo_do_campo("Líder opcional").mt_2())
            .child(linha().child(manual).children(lideres))
            .child(
                texto_pequeno(
                    "O líder sugere a sequência quando você pedir. A consulta usa o motor. Delegar por função dispensa a consulta. Só você envia o pedido.",
                    tema::texto_secundario(),
                )
                .whitespace_normal(),
            )
            .child(linha().mt_2().child(salvar).children((!foto.membros.is_empty()).then(|| Self::voltar_ao_canal(cx))))
    }

    fn conversa_do_canal(sessao: &SessaoAberta, tela: &TelaDoCanal, foto: &Canal, cx: &mut Context<Self>) -> gpui::Div {
        let ordem = &tela.compositor.ordem;
        let mencoes = foto
            .membros
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let pos = ordem.iter().position(|bot| bot == id);
                let rotulo = nome(sessao, id);
                let bot_id = id.clone();
                let texto = pos.map_or_else(|| rotulo.clone(), |i| format!("{} · {rotulo}", i + 1));
                opcao_da_lista(("mencao", i), format!("mencao-{i}"), texto, pos.is_some())
                    .on_click(cx.listener(move |j, _, _, cx| j.editar_canal(cx, |tela| tela.compositor.mencionar(&bot_id))))
            })
            .collect::<Vec<_>>();
        let fluxos = foto
            .fluxos
            .iter()
            .enumerate()
            .map(|(i, f)| {
                if !foto.inclui_todos(&f.ordem) {
                    return div()
                        .id(("fluxo", i))
                        .debug_selector(move || format!("fluxo-indisponivel-{i}"))
                        .py_1()
                        .px_3()
                        .max_w_full()
                        .rounded_md()
                        .border_1()
                        .border_color(tema::divisoria())
                        .child(texto_pequeno(format!("{} · membro ausente", f.nome), tema::texto_secundario()).truncate());
                }
                let ordem = f.ordem.clone();
                opcao_da_lista(("fluxo", i), format!("fluxo-{i}"), f.nome.clone(), false).on_click(cx.listener(move |j, _, _, cx| {
                    j.editar_canal(cx, |tela| {
                        if let Some(dados) = &tela.dados {
                            tela.compositor.escolher(dados, ordem.clone())?
                        }
                        Ok(())
                    })
                }))
            })
            .collect::<Vec<_>>();
        let sugerir = foto.lider_id.as_ref().map(|_| {
            botao("sugerir-canal", "Consultar líder", false)
                .debug_selector(|| "sugerir-canal".into())
                .on_click(cx.listener(|j, _, _, cx| j.compor_no_canal(true, cx)))
        });
        let dica = if tela.compositor.funcao_inicial.is_some() {
            "Confira a ordem antes de enviar. O histórico da conversa fica de fora. Compartilhar memória exige uma escolha separada.".into()
        } else {
            foto.lider_id.as_ref().map_or_else(
                || "Selecione os bots na ordem de execução.".into(),
                |id| format!("Líder {} · Consulte para receber uma sugestão ou selecione os bots diretamente.", nome(sessao, id)),
            )
        };
        let enviar = botao("enviar-canal", "Enviar pedido", true)
            .debug_selector(|| "enviar-canal".into())
            .on_click(cx.listener(|j, _, _, cx| j.compor_no_canal(false, cx)));
        let perfil = |id: &String| sessao.bots.iter().find(|b| b.id == *id).and_then(|b| b.especialidade.as_ref());
        let delegar = if let [id] = ordem.as_slice()
            && perfil(id).is_some_and(|p| !p.proxima.is_empty())
        {
            let inicio = id.clone();
            Some(botao("delegar-canal", "Delegar por função", false).debug_selector(|| "delegar-canal".into()).on_click(cx.listener(
                move |j, _, _, cx| j.pedir_no_canal(Acao::Distribuir(Delegacao { inicio: Some(inicio.clone()), funcao: None }), cx),
            )))
        } else {
            None
        };
        let memoria = if let [.., origem, destino] = ordem.as_slice()
            && perfil(origem).is_some()
            && perfil(destino).is_some_and(|p| p.funcao == "revisao")
        {
            Some(Self::memoria_no_canal(tela, origem, destino, cx))
        } else {
            None
        };
        let compositor = bloco()
            .child(texto_pequeno(dica, tema::texto_secundario()).whitespace_normal())
            .child(tela.texto.clone())
            .children((!fluxos.is_empty()).then(|| linha().child(rotulo_do_campo("Usar fluxo")).children(fluxos)))
            .child(linha().children(mencoes))
            .children((!ordem.is_empty()).then(|| {
                texto_pequeno(sequencia(sessao, ordem), tema::texto_forte()).whitespace_normal().debug_selector(|| "ordem-canal".into())
            }))
            .children(memoria)
            .child(linha().child(enviar).children(delegar).children(sugerir).child(texto_pequeno(
                format!("Até {} etapas · clique de novo para remover", limites::ETAPAS_DO_CANAL),
                tema::texto_secundario(),
            )));
        let pedidos =
            foto.pedidos.iter().enumerate().map(|(i, pedido)| Self::pedido_do_canal(sessao, foto, pedido, i, cx)).collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(compositor)
            .child(rotulo_do_campo("Pedidos recentes"))
            .children(
                pedidos
                    .is_empty()
                    .then(|| texto_pequeno("Aqui aparecerão os pedidos e as entregas de cada bot.", tema::texto_secundario())),
            )
            .children(pedidos)
    }

    fn memoria_no_canal(tela: &TelaDoCanal, origem: &str, destino: &str, cx: &mut Context<Self>) -> gpui::Div {
        let (origem, destino) = (origem.to_owned(), destino.to_owned());
        let cancelar = botao("ocultar-memoria", "Sem compartilhar", false).on_click(cx.listener(|j, _, _, cx| {
            j.editar_canal(cx, |t| {
                t.trechos.clear();
                t.compositor.compartilhar = None;
                Ok(())
            })
        }));
        if let Some(trecho) = &tela.compositor.compartilhar {
            return linha()
                .child(texto_pequeno(
                    format!("Linha {} de MEMORY.md selecionada para esta revisão", trecho.linha + 1),
                    tema::estado_de_aviso(),
                ))
                .child(cancelar);
        }
        if tela.trechos.is_empty() {
            return linha().child(
                botao("memoria-canal", "Escolher linha de MEMORY.md para revisão", false)
                    .debug_selector(|| "memoria-canal".into())
                    .on_click(cx.listener(move |j, _, _, cx| j.pedir_no_canal(Acao::Memoria(origem.clone(), destino.clone()), cx))),
            );
        }
        let opcoes = tela
            .trechos
            .iter()
            .enumerate()
            .map(|(i, (trecho, linha))| {
                let trecho = trecho.clone();
                div()
                    .id(("trecho", i))
                    .debug_selector(move || format!("trecho-{i}"))
                    .cursor_pointer()
                    .p_2()
                    .rounded_md()
                    .bg(tema::elevado())
                    .hover(|s| s.bg(tema::sob_o_mouse()))
                    .whitespace_normal()
                    .child(format!("{} · {linha}", trecho.linha + 1))
                    .on_click(cx.listener(move |j, _, _, cx| {
                        j.editar_canal(cx, |t| {
                            t.compositor.compartilhar = Some(trecho.clone());
                            t.trechos.clear();
                            Ok(())
                        })
                    }))
            })
            .collect::<Vec<_>>();
        bloco()
            .child(
                texto_pequeno(
                    format!(
                        "Escolha uma linha de até {} caracteres para o último revisor. O parecer ficará visível no canal.",
                        limites::TRECHO_MEMORIA
                    ),
                    tema::texto_secundario(),
                )
                .whitespace_normal(),
            )
            .children(opcoes)
            .child(linha().child(cancelar))
    }

    fn pedido_do_canal(sessao: &SessaoAberta, foto: &Canal, pedido: &PedidoDoCanal, i: usize, cx: &mut Context<Self>) -> gpui::Div {
        let etapas = pedido
            .etapas
            .iter()
            .enumerate()
            .map(|(n, etapa)| {
                let tarefa_id = etapa.tarefa_id.clone();
                let bot_id = etapa.bot_id.clone();
                let cor = sessao.bots.iter().find(|b| b.id == bot_id).map_or_else(tema::texto_secundario, cor_de);
                // O servidor já marca a prévia cortada. A tarefa guarda a resposta inteira.
                let mensagem = etapa.resposta.as_ref().map(|texto| div().whitespace_normal().child(texto.clone()));
                let indice = i * limites::ETAPAS_DO_CANAL + n;
                let abrir = botao(("tarefa-do-canal", indice), "Abrir tarefa", false)
                    .flex_none()
                    .debug_selector(move || format!("tarefa-do-canal-{i}-{n}"))
                    .on_click(cx.listener(move |j, _, _, cx| {
                        j.ir_ao_destino(Destino::Tarefa { tarefa_id: tarefa_id.clone(), bot_id: bot_id.clone(), aprovacao_id: None }, cx)
                    }));
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pl_3()
                    .border_l_2()
                    .border_color(cor)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(titulo(nome(sessao, &etapa.bot_id)).truncate().flex_1())
                            .child(texto_pequeno(estado_da_etapa(etapa).to_owned(), tema::texto_secundario()))
                            .child(abrir),
                    )
                    .children(mensagem)
            })
            .collect::<Vec<_>>();
        let mut cartao = bloco()
            .debug_selector(move || format!("pedido-canal-{i}"))
            .child(texto_pequeno(
                format!("Você · Pedido {}", awikabot_cliente::quadro::codigo_do_pedido(&pedido.id)),
                tema::texto_secundario(),
            ))
            .child(div().whitespace_normal().child(pedido.texto.clone()))
            .child(texto_pequeno(sequencia(sessao, &pedido.ordem), tema::texto_secundario()).whitespace_normal())
            .children(
                (pedido.revisao_privada == Some(true))
                    .then(|| texto_pequeno("Revisão com memória · repasse encerrado", tema::estado_de_aviso())),
            )
            .children(etapas);
        if pedido.parado {
            return cartao.child(texto_pequeno("Fluxo parado", tema::estado_de_aviso()));
        }
        if let Some(motivo) = &pedido.bloqueio {
            cartao = cartao.child(texto_pequeno(motivo.clone(), tema::estado_de_aviso()).whitespace_normal());
        }
        let Some(ultima) = pedido.etapas.last() else { return cartao };
        let tarefa_id = ultima.tarefa_id.clone();
        let pedido_id = pedido.id.clone();
        if entrega(pedido).is_some() {
            if !foto.inclui_todos(&pedido.ordem) {
                return cartao.child(
                    texto_pequeno("Reintegre os membros desta entrega à equipe para repassar ou salvar o fluxo.", tema::texto_secundario())
                        .whitespace_normal(),
                );
            }
            let repasse = (pedido.revisao_privada != Some(true)
                && pedido.ordem.len() < limites::ETAPAS_DO_CANAL
                && foto.membros.iter().any(|id| !pedido.ordem.contains(id)))
            .then(|| {
                let (pedido_id, tarefa_id) = (pedido_id.clone(), tarefa_id.clone());
                botao(("repassar", i), "Repassar", false).debug_selector(move || format!("repassar-{i}")).on_click(cx.listener(
                    move |j, _, _, cx| {
                        j.mostrar_no_canal(Painel::Repassar { pedido_id: pedido_id.clone(), tarefa_id: tarefa_id.clone() }, cx)
                    },
                ))
            });
            let salvar = botao(("salvar-fluxo", i), "Salvar como fluxo", false)
                .debug_selector(move || format!("salvar-fluxo-{i}"))
                .on_click(cx.listener(move |j, _, _, cx| {
                    j.mostrar_no_canal(Painel::Salvar { pedido_id: pedido_id.clone(), tarefa_id: tarefa_id.clone() }, cx)
                }));
            cartao.child(linha().children(repasse).child(salvar))
        } else if !pedido.pode_parar {
            cartao
        } else {
            let parada = ParadaDoCanal { pedido_id, tarefa_id, tentativa: ultima.tentativa };
            cartao.child(
                linha().child(
                    botao(("parar-canal", i), "Parar fluxo", false)
                        .debug_selector(move || format!("parar-canal-{i}"))
                        .on_click(cx.listener(move |j, _, _, cx| j.pedir_no_canal(Acao::Parar(parada.clone()), cx))),
                ),
            )
        }
    }

    fn salvar_fluxo(tela: &TelaDoCanal, pedido_id: &str, tarefa_id: &str, cx: &mut Context<Self>) -> gpui::Div {
        let (pedido_id, tarefa_id) = (pedido_id.to_owned(), tarefa_id.to_owned());
        let salvar = botao("confirmar-fluxo", "Salvar fluxo", true).debug_selector(|| "confirmar-fluxo".into()).on_click(cx.listener(
            move |j, _, _, cx| {
                let Some(tela) = j.canal_mut() else { return };
                let nome = tela.nome_fluxo.read(cx).texto().trim().to_owned();
                if nome.is_empty() {
                    tela.aviso = Some("Dê um nome ao fluxo.".into());
                    cx.notify();
                    return;
                }
                j.pedir_no_canal(Acao::Salvar(NovoFluxoDoCanal { pedido_id: pedido_id.clone(), tarefa_id: tarefa_id.clone(), nome }), cx)
            },
        ));
        bloco()
            .child(titulo("Salvar como fluxo"))
            .child(
                texto_pequeno("O fluxo guarda só a ordem dos bots. Escreva um novo pedido a cada uso. Os arquivos ficam na pasta compartilhada do ambiente.", tema::texto_secundario())
                    .whitespace_normal(),
            )
            .child(tela.nome_fluxo.clone())
            .child(linha().child(salvar).child(Self::voltar_ao_canal(cx)))
    }

    fn repassar_entrega(sessao: &SessaoAberta, foto: &Canal, pedido_id: &str, tarefa_id: &str, cx: &mut Context<Self>) -> gpui::Div {
        let mut corpo = bloco().child(titulo("Repassar entrega"));
        if let Some(pedido) = foto.pedidos.iter().find(|p| p.id == pedido_id && entrega(p).is_some_and(|e| e.tarefa_id == tarefa_id)) {
            let opcoes = foto
                .membros
                .iter()
                .filter(|id| !pedido.ordem.contains(id))
                .enumerate()
                .map(|(n, id)| {
                    let repasse = RepasseDoCanal { pedido_id: pedido_id.to_owned(), tarefa_id: tarefa_id.to_owned(), bot_id: id.clone() };
                    opcao_da_lista(("repassar-para", n), format!("repassar-para-{n}"), nome(sessao, id), false)
                        .on_click(cx.listener(move |j, _, _, cx| j.pedir_no_canal(Acao::Repassar(repasse.clone()), cx)))
                })
                .collect::<Vec<_>>();
            corpo = corpo
                .child(div().whitespace_normal().child(pedido.texto.clone()))
                .child(
                    texto_pequeno("Clique em um membro para iniciar a próxima etapa com a entrega anterior.", tema::texto_secundario())
                        .whitespace_normal(),
                )
                .child(linha().children(opcoes));
        } else {
            corpo = corpo.child(texto_pequeno("A entrega mudou. Confira o pedido no canal.", tema::estado_de_aviso()));
        }
        corpo.child(linha().child(Self::voltar_ao_canal(cx)))
    }
}
