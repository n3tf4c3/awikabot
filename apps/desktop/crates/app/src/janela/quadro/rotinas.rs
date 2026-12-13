//! A tela de rotinas do quadro: a lista delas, com ligar e desligar em cada linha, e o formulário
//! de criar, editar, rodar agora e apagar uma rotina, com o histórico dos disparos dela.
//!
//! As regras do formulário e os textos da tela ficam em `awikabot_cliente::rotinas`, sem GPUI.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use awikabot_cliente::api::{Credencial, ErroApi};
use awikabot_cliente::catalogo::rotulo_do_bot;
use awikabot_cliente::contrato::{ExecucaoDeRotina, FrequenciaDeRotina, Rotina, limites};
use awikabot_cliente::formulario_tarefa::PRIORIDADES;
use awikabot_cliente::quadro::mensagem_da_recusa;
use awikabot_cliente::recarga::Carga;
use awikabot_cliente::rotinas::{
    AJUDA_DA_ROTINA, AJUDA_DO_MINUTO, AVISO_DO_ACESSO, CamposRotina, DIAS_DA_SEMANA, ErrosRotina, FREQUENCIAS, FUSO_PADRAO,
    campos_da_rotina, edicao_da_rotina, edicao_de_ligar, estado_da_rotina, frase_do_horario, frequencia_do_valor, fuso_no_formato,
    horario_do_texto, linha_da_execucao, rotulo_da_frequencia, texto_do_horario, validar_rotina, valor_da_frequencia,
};
use gpui::{App, Context, Entity, Focusable, SharedString, Subscription, div, prelude::*, px};

use super::super::{Janela, SessaoAberta, Tela, botao, rotulo_do_campo, texto_pequeno};
use super::Lugar;
use super::formularios::{campo_com_aviso, opcao_da_lista};
use crate::campo::{CampoDeTexto, Confirmado};
use crate::tema;

/// A tela de rotinas: a lista delas e, no lugar dela, o formulário de uma. Fica por cima de tudo o
/// que o quadro mostra, como a de templates, e as duas não ficam abertas juntas.
pub(in crate::janela) struct TelaDeRotinas {
    pub(super) formulario: Option<FormularioDeRotina>,
    /// As rotinas cujo pedido de ligar ou desligar saiu e ainda não voltou: o botão delas espera.
    ligando: HashSet<String>,
}

impl TelaDeRotinas {
    /// Os campos de texto, na ordem em que o Tab passa por eles: os do formulário, se há um aberto.
    pub(in crate::janela) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        self.formulario
            .iter()
            .flat_map(|formulario| [&formulario.titulo, &formulario.descricao, &formulario.horario, &formulario.fuso])
            .collect()
    }
}

/// O pedido do formulário de rotina que saiu e ainda não voltou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PedidoDaRotina {
    Salvar,
    Apagar,
    Rodar,
}

/// O histórico da rotina em edição, buscado quando o formulário abre e de novo quando ela dispara.
struct Historico {
    carga: Carga,
    execucoes: Vec<ExecucaoDeRotina>,
    /// O último pedido que saiu: só a resposta dele vale.
    pedido: u64,
    /// A `atualizada_em` da rotina quando o pedido saiu: a agenda que dispara muda a rotina, e o
    /// histórico é buscado de novo.
    da_versao: u64,
}

pub(super) struct FormularioDeRotina {
    /// Qual abertura é esta, tirada de `aberturas_de_tarefa`, como no formulário de template.
    pub(super) abertura: u64,
    /// A rotina em edição, como estava quando o formulário abriu; `None` quando é uma rotina nova.
    pub(super) rotina: Option<Rotina>,
    pub(super) titulo: Entity<CampoDeTexto>,
    pub(super) descricao: Entity<CampoDeTexto>,
    /// "HH:MM", lido por `horario_do_texto`.
    pub(super) horario: Entity<CampoDeTexto>,
    pub(super) fuso: Entity<CampoDeTexto>,
    pub(super) ambiente_id: String,
    pub(super) bot_id: String,
    pub(super) template_id: Option<String>,
    pub(super) prioridade: i64,
    /// A frequência, no valor do contrato: numa rotina de um servidor mais novo, pode ser uma que a
    /// lista não tem, e fica como veio até a pessoa escolher outra.
    pub(super) frequencia: String,
    pub(super) dia_da_semana: Option<i64>,
    /// A pessoa já tentou salvar: daí em diante o aviso de cada campo acompanha o que está nele.
    pub(super) tentou: bool,
    pub(super) pedido: Option<PedidoDaRotina>,
    historico: Historico,
    /// Enter no título salva.
    _confirmado: Subscription,
}

impl FormularioDeRotina {
    pub(super) fn campos(&self, cx: &App) -> CamposRotina {
        // O horário que não se lê vem como -1: a validação o recusa com a frase do campo.
        let (hora, minuto) = horario_do_texto(self.horario.read(cx).texto()).unwrap_or((-1, -1));
        CamposRotina {
            titulo: self.titulo.read(cx).texto().to_owned(),
            descricao: self.descricao.read(cx).texto().to_owned(),
            ambiente_id: self.ambiente_id.clone(),
            bot_id: self.bot_id.clone(),
            template_id: self.template_id.clone(),
            prioridade: self.prioridade,
            frequencia: self.frequencia.clone(),
            hora,
            minuto,
            dia_da_semana: self.dia_da_semana,
            fuso: self.fuso.read(cx).texto().trim().to_owned(),
        }
    }

    /// O histórico já chegou do servidor.
    #[cfg(test)]
    pub(super) fn historico_pronto(&self) -> bool {
        self.historico.carga == Carga::Pronta
    }

    /// Quantos disparos o histórico mostra.
    #[cfg(test)]
    pub(super) fn execucoes(&self) -> usize {
        self.historico.execucoes.len()
    }

    /// O aviso de cada campo: nenhum antes da primeira tentativa de salvar, e depois dela, o do que
    /// está no campo agora.
    pub(super) fn erros(&self, cx: &App) -> ErrosRotina {
        if !self.tentou {
            return ErrosRotina::default();
        }
        validar_rotina(&self.campos(cx)).err().unwrap_or_default()
    }
}

/// O que um pedido da tela de rotinas leva de volta: de qual formulário saiu, para a resposta não
/// mexer em outro, e a revisão da rotina lida antes de ele sair.
pub(super) struct PedidoDeRotina {
    pub(super) credencial: Credencial,
    pub(super) abertura: u64,
    pub(super) revisao: u64,
}

pub(super) const AVISO_DE_ROTINA_APAGADA: &str = "A rotina foi apagada em outro aparelho.";
/// O que a tela diz quando o servidor ainda não tem rotinas: ele é de antes delas.
pub(super) const SERVIDOR_SEM_ROTINAS: &str = "Este servidor ainda não tem rotinas. Atualize o servidor para usá-las.";

/// O fuso do sistema, como a base de fusos o escreve, para a rotina nova; o da tabela de casos se o
/// sistema não disser um no formato do contrato.
fn fuso_do_sistema() -> String {
    iana_time_zone::get_timezone().ok().filter(|fuso| fuso_no_formato(fuso)).unwrap_or_else(|| FUSO_PADRAO.to_owned())
}

/// Agora, em milissegundos, como o servidor conta o tempo da rotina.
fn agora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |desde| u64::try_from(desde.as_millis()).unwrap_or(u64::MAX))
}

impl Janela {
    // --- A tela de rotinas ----------------------------------------------------------------

    /// "Rotinas", no cabeçalho do quadro: a lista delas toma o lugar do que o quadro mostra, como a
    /// de templates, que sai da frente.
    pub(super) fn abrir_rotinas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        sessao.sair_da_tela_de_templates();
        sessao.sair_da_tela_do_canal();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        if aberto.rotinas.is_some() {
            return;
        }
        aberto.rotinas = Some(TelaDeRotinas { formulario: None, ligando: HashSet::new() });
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = None;
        // A lista não tem campo: o teclado fica na janela.
        self.foco_pendente = Some(self.foco.clone());
        cx.notify();
    }

    /// "Fechar", na lista de rotinas, e o Esc depois do formulário: volta ao que estava por baixo.
    pub(in crate::janela) fn fechar_rotinas(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        if !sessao.sair_da_tela_de_rotinas() {
            return;
        }
        if sessao.formulario.is_none() && sessao.motores.is_none() {
            self.foco_pendente = Some(sessao.foco_do_lugar(&self.foco, cx));
        }
        cx.notify();
    }

    /// Esc na tela de rotinas: fecha o formulário, se há um, e senão a tela. Devolve `false` se ela
    /// não estava aberta: o Esc é de outra camada.
    pub(in crate::janela) fn fechar_camada_de_rotinas(&mut self, cx: &mut Context<Self>) -> bool {
        let Tela::Sessao(sessao) = &self.tela else { return false };
        let Some(rotinas) = sessao.tela_de_rotinas() else { return false };
        if rotinas.formulario.is_some() {
            self.fechar_formulario_de_rotina(None, cx);
        } else {
            self.fechar_rotinas(cx);
        }
        true
    }

    fn tela_de_rotinas_mut(&mut self) -> Option<&mut TelaDeRotinas> {
        let Tela::Sessao(sessao) = &mut self.tela else { return None };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return None };
        aberto.rotinas.as_mut()
    }

    fn formulario_de_rotina_mut(&mut self) -> Option<&mut FormularioDeRotina> {
        self.tela_de_rotinas_mut()?.formulario.as_mut()
    }

    /// Abre o formulário de rotina no lugar da lista: para uma nova, no ambiente aberto, com o bot
    /// selecionado (ou o primeiro) e o fuso do sistema; ou com a rotina, e o histórico dela.
    fn abrir_formulario_de_rotina(&mut self, rotina_id: Option<&str>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        if sessao.tela_de_rotinas().is_none() {
            return;
        }
        let rotina = match rotina_id {
            Some(rotina_id) => {
                let Some(rotina) = sessao.quadro.rotina(rotina_id) else { return };
                Some(rotina.clone())
            }
            None => None,
        };
        let campos = match &rotina {
            Some(rotina) => campos_da_rotina(rotina),
            None => CamposRotina {
                ambiente_id: sessao.ambiente_aberto().unwrap_or_default().to_owned(),
                bot_id: sessao.selecionado.clone().or_else(|| sessao.bots.first().map(|bot| bot.id.clone())).unwrap_or_default(),
                fuso: fuso_do_sistema(),
                ..CamposRotina::default()
            },
        };
        let campo = |dica: &'static str, limite: usize, texto: &str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut campo = CampoDeTexto::new(dica, limite, cx);
                campo.definir(texto, cx);
                campo
            })
        };
        let titulo = campo("O título de cada tarefa que a rotina cria", limites::TITULO_TAREFA, &campos.titulo, cx);
        // Na descrição, Enter quebra a linha: o que salva é o botão, ou Enter no título.
        let descricao = cx.new(|cx| {
            let mut campo = CampoDeTexto::area("O que o bot faz a cada vez", limites::DESCRICAO_TAREFA, (4, 10), false, cx);
            campo.definir(&campos.descricao, cx);
            campo
        });
        let hora = u64::try_from(campos.hora).unwrap_or_default();
        let minuto = u64::try_from(campos.minuto).unwrap_or_default();
        let horario = campo("HH:MM", 5, &texto_do_horario(hora, minuto), cx);
        let fuso = campo("America/Sao_Paulo", limites::FUSO, &campos.fuso, cx);
        let confirmado = cx.subscribe(&titulo, |janela: &mut Self, _, _: &Confirmado, cx| janela.salvar_rotina(cx));
        self.foco_pendente = Some(titulo.focus_handle(cx));
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        sessao.aberturas_de_tarefa += 1;
        let abertura = sessao.aberturas_de_tarefa;
        sessao.aviso_do_quadro = None;
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(rotinas) = &mut aberto.rotinas else { return };
        let da_versao = rotina.as_ref().map_or(0, |rotina| rotina.atualizada_em);
        let rotina_id = rotina.as_ref().map(|rotina| rotina.id.clone());
        rotinas.formulario = Some(FormularioDeRotina {
            abertura,
            rotina,
            titulo,
            descricao,
            horario,
            fuso,
            ambiente_id: campos.ambiente_id,
            bot_id: campos.bot_id,
            template_id: campos.template_id,
            prioridade: campos.prioridade,
            frequencia: campos.frequencia,
            dia_da_semana: campos.dia_da_semana,
            tentou: false,
            pedido: None,
            historico: Historico { carga: Carga::Carregando, execucoes: Vec::new(), pedido: 0, da_versao },
            _confirmado: confirmado,
        });
        if let Some(rotina_id) = rotina_id {
            self.buscar_historico(&credencial, abertura, rotina_id, da_versao, cx);
        }
        cx.notify();
    }

    /// Busca o histórico da rotina do formulário. A resposta só vale para a mesma abertura e se
    /// nenhum pedido saiu depois deste.
    fn buscar_historico(&mut self, credencial: &Credencial, abertura: u64, rotina_id: String, da_versao: u64, cx: &mut Context<Self>) {
        let Some(formulario) = self.formulario_de_rotina_mut().filter(|formulario| formulario.abertura == abertura) else { return };
        formulario.historico.pedido += 1;
        formulario.historico.da_versao = da_versao;
        let pedido = formulario.historico.pedido;
        let credencial = credencial.clone();
        let de_volta = credencial.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.listar_execucoes(&credencial, &rotina_id),
            move |janela, resposta, cx| {
                if matches!(resposta, Err(ErroApi::NaoAutenticado)) {
                    janela.conferir::<()>(&de_volta, Err(ErroApi::NaoAutenticado), cx);
                    return;
                }
                let Some(formulario) = janela.formulario_de_rotina_de(&de_volta, abertura) else { return };
                if formulario.historico.pedido != pedido {
                    return;
                }
                match resposta {
                    Ok(lista) => {
                        formulario.historico.execucoes = lista.execucoes;
                        formulario.historico.carga = Carga::Pronta;
                    }
                    Err(_) => formulario.historico.carga = Carga::Falhou,
                }
                cx.notify();
            },
        );
    }

    fn buscar_historico_de_novo(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Some(formulario) = sessao.tela_de_rotinas().and_then(|rotinas| rotinas.formulario.as_ref()) else { return };
        let Some(rotina) = formulario.rotina.as_ref().and_then(|rotina| sessao.quadro.rotina(&rotina.id)) else { return };
        let (abertura, rotina_id, versao) = (formulario.abertura, rotina.id.clone(), rotina.atualizada_em);
        if let Some(formulario) = self.formulario_de_rotina_mut() {
            formulario.historico.carga = Carga::Carregando;
        }
        self.buscar_historico(&credencial, abertura, rotina_id, versao, cx);
        cx.notify();
    }

    /// Escolhe um item numa das listas do formulário de rotina.
    fn escolher_na_rotina(&mut self, escolha: impl FnOnce(&mut FormularioDeRotina), cx: &mut Context<Self>) {
        let Some(formulario) = self.formulario_de_rotina_mut() else { return };
        escolha(formulario);
        cx.notify();
    }

    /// Fecha o formulário de rotina, sem salvar, e volta à lista. O pedido que ele já mandou segue,
    /// e a resposta vale para o quadro. `aviso` diz à pessoa por que ele fechou sozinho.
    fn fechar_formulario_de_rotina(&mut self, aviso: Option<SharedString>, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(rotinas) = &mut aberto.rotinas else { return };
        if rotinas.formulario.take().is_none() {
            return;
        }
        sessao.aberturas_de_tarefa += 1;
        sessao.aviso_do_quadro = aviso;
        // A lista não tem campo: o teclado fica na janela.
        if sessao.formulario.is_none() && sessao.motores.is_none() {
            self.foco_pendente = Some(self.foco.clone());
        }
        cx.notify();
    }

    /// O quadro mudou, pela foto ou pelo fluxo. O formulário cuja rotina não existe mais fecha, e a
    /// pessoa fica sabendo por quê, menos quando foi ela mesma quem a apagou; a rotina que disparou
    /// tem o histórico buscado de novo.
    pub(super) fn conferir_formulario_de_rotina(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &self.tela else { return };
        let Some(formulario) = sessao.tela_de_rotinas().and_then(|rotinas| rotinas.formulario.as_ref()) else { return };
        let Some(rotina) = &formulario.rotina else { return };
        match sessao.quadro.rotina(&rotina.id) {
            None => {
                // O evento do "Apagar" deste app pode chegar antes da resposta do pedido.
                let daqui = formulario.pedido == Some(PedidoDaRotina::Apagar);
                self.fechar_formulario_de_rotina((!daqui).then(|| AVISO_DE_ROTINA_APAGADA.into()), cx);
            }
            Some(no_quadro) if no_quadro.atualizada_em != formulario.historico.da_versao => self.buscar_historico_de_novo(cx),
            Some(_) => {}
        }
    }

    /// O formulário de rotina desta sessão, se ainda for o da abertura que fez o pedido.
    fn formulario_de_rotina_de(&mut self, credencial: &Credencial, abertura: u64) -> Option<&mut FormularioDeRotina> {
        let Lugar::Quadro(aberto) = &mut self.sessao_de(credencial)?.lugar else { return None };
        aberto.rotinas.as_mut()?.formulario.as_mut().filter(|formulario| formulario.abertura == abertura)
    }

    /// O pedido do formulário de rotina não deu certo: a frase vai ao aviso do quadro, e o
    /// formulário fica com o que a pessoa digitou. Se ele já fechou, não há a quem dizer.
    fn recusa_no_formulario_de_rotina(&mut self, credencial: &Credencial, abertura: u64, erro: &ErroApi, cx: &mut Context<Self>) {
        if matches!(erro, ErroApi::NaoAutenticado) {
            self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
            return;
        }
        let Some(formulario) = self.formulario_de_rotina_de(credencial, abertura) else { return };
        formulario.pedido = None;
        if let Some(sessao) = self.sessao_de(credencial) {
            sessao.aviso_do_quadro = Some(mensagem_da_recusa(erro).into());
        }
        cx.notify();
    }

    pub(super) fn salvar_rotina(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.rotinas.as_mut().and_then(|rotinas| rotinas.formulario.as_mut()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.tentou = true;
        sessao.aviso_do_quadro = None;
        let entrada = match validar_rotina(&formulario.campos(cx)) {
            Ok(entrada) => entrada,
            Err(erros) => {
                // O teclado vai para o primeiro campo de texto a corrigir.
                let a_corrigir = if erros.titulo.is_some() {
                    Some(&formulario.titulo)
                } else if erros.descricao.is_some() {
                    Some(&formulario.descricao)
                } else if erros.horario().is_some() {
                    Some(&formulario.horario)
                } else if erros.fuso.is_some() {
                    Some(&formulario.fuso)
                } else {
                    None
                };
                if let Some(campo) = a_corrigir {
                    self.foco_pendente = Some(campo.focus_handle(cx));
                }
                cx.notify();
                return;
            }
        };
        let abertura = formulario.abertura;
        match &formulario.rotina {
            None => {
                formulario.pedido = Some(PedidoDaRotina::Salvar);
                // A rotina que o app ainda não conhecia tem a revisão 0; se o fluxo a trouxe antes da
                // resposta, vale a do fluxo.
                let pedido = PedidoDeRotina { credencial: credencial.clone(), abertura, revisao: 0 };
                self.em_segundo_plano(
                    cx,
                    move |api| api.criar_rotina(&credencial, &entrada),
                    move |janela, resposta, cx| janela.ao_salvar_rotina(&pedido, resposta, cx),
                );
            }
            Some(rotina) => match edicao_da_rotina(rotina, &entrada) {
                // Nada mudou: salvar é só fechar.
                None => self.fechar_formulario_de_rotina(None, cx),
                Some(edicao) => {
                    let rotina_id = rotina.id.clone();
                    let revisao = sessao.quadro.revisao_da_rotina(&rotina_id);
                    formulario.pedido = Some(PedidoDaRotina::Salvar);
                    let pedido = PedidoDeRotina { credencial: credencial.clone(), abertura, revisao };
                    self.em_segundo_plano(
                        cx,
                        move |api| api.editar_rotina(&credencial, &rotina_id, &edicao),
                        move |janela, resposta, cx| janela.ao_salvar_rotina(&pedido, resposta, cx),
                    );
                }
            },
        }
        cx.notify();
    }

    /// A resposta de criar ou de editar uma rotina. Ela entra no quadro se o fluxo não a mudou no
    /// meio; o formulário só fecha se ainda é o que fez o pedido.
    fn ao_salvar_rotina(&mut self, pedido: &PedidoDeRotina, resposta: Result<Rotina, ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        let rotina = match resposta {
            Ok(rotina) => rotina,
            Err(erro) => return self.recusa_no_formulario_de_rotina(&pedido.credencial, pedido.abertura, &erro, cx),
        };
        sessao.quadro.aplicar_resposta_da_rotina(rotina, pedido.revisao);
        cx.notify();
        if self.formulario_de_rotina_de(&pedido.credencial, pedido.abertura).is_some() {
            self.fechar_formulario_de_rotina(None, cx);
        }
    }

    /// "Ligar" ou "Desligar", na linha da rotina ou no formulário dela: uma edição só com `ligada`,
    /// e o contrário do que o quadro tem agora. Um pedido por rotina de cada vez.
    fn alternar_rotina(&mut self, rotina_id: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Some(ligada) = sessao.quadro.rotina(rotina_id).map(|rotina| rotina.ligada) else { return };
        let revisao = sessao.quadro.revisao_da_rotina(rotina_id);
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(rotinas) = &mut aberto.rotinas else { return };
        if !rotinas.ligando.insert(rotina_id.to_owned()) {
            return;
        }
        sessao.aviso_do_quadro = None;
        let (rotina_id, da_resposta) = (rotina_id.to_owned(), rotina_id.to_owned());
        let de_volta = credencial.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.editar_rotina(&credencial, &rotina_id, &edicao_de_ligar(!ligada)),
            move |janela, resposta, cx| janela.depois_de_alternar_rotina(&de_volta, &da_resposta, revisao, resposta, cx),
        );
        cx.notify();
    }

    fn depois_de_alternar_rotina(
        &mut self,
        credencial: &Credencial,
        rotina_id: &str,
        revisao: u64,
        resposta: Result<Rotina, ErroApi>,
        cx: &mut Context<Self>,
    ) {
        let Some(sessao) = self.sessao_de(credencial) else { return };
        if let Lugar::Quadro(aberto) = &mut sessao.lugar
            && let Some(rotinas) = &mut aberto.rotinas
        {
            rotinas.ligando.remove(rotina_id);
        }
        match resposta {
            Ok(rotina) => {
                sessao.quadro.aplicar_resposta_da_rotina(rotina, revisao);
            }
            Err(ErroApi::NaoAutenticado) => {
                self.conferir::<()>(credencial, Err(ErroApi::NaoAutenticado), cx);
                return;
            }
            // A frase só aparece se a tela de rotinas ainda está aberta: o aviso é do quadro.
            Err(erro) if sessao.tela_de_rotinas().is_some() => sessao.aviso_do_quadro = Some(mensagem_da_recusa(&erro).into()),
            Err(_) => {}
        }
        cx.notify();
    }

    /// "Rodar agora", no formulário de edição: cria a tarefa da rotina na hora, sem mexer no horário
    /// dela, e o histórico mostra o que deu. Roda a rotina como está no servidor, não o que está no
    /// formulário sem salvar.
    fn rodar_rotina(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.rotinas.as_mut().and_then(|rotinas| rotinas.formulario.as_mut()) else { return };
        let Some(rotina_id) = formulario.rotina.as_ref().map(|rotina| rotina.id.clone()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.pedido = Some(PedidoDaRotina::Rodar);
        let abertura = formulario.abertura;
        sessao.aviso_do_quadro = None;
        let de_volta = credencial.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.rodar_rotina(&credencial, &rotina_id),
            move |janela, resposta, cx| {
                if let Err(erro) = resposta {
                    return janela.recusa_no_formulario_de_rotina(&de_volta, abertura, &erro, cx);
                }
                let Some(formulario) = janela.formulario_de_rotina_de(&de_volta, abertura) else { return };
                formulario.pedido = None;
                janela.buscar_historico_de_novo(cx);
            },
        );
        cx.notify();
    }

    /// "Apagar rotina", no formulário de edição. Não pede confirmação, como o template: a rotina não
    /// guarda trabalho, e as tarefas que ela já criou ficam no quadro.
    fn apagar_rotina(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(sessao) = &mut self.tela else { return };
        let credencial = sessao.credencial.clone();
        let Lugar::Quadro(aberto) = &mut sessao.lugar else { return };
        let Some(formulario) = aberto.rotinas.as_mut().and_then(|rotinas| rotinas.formulario.as_mut()) else { return };
        let Some(rotina_id) = formulario.rotina.as_ref().map(|rotina| rotina.id.clone()) else { return };
        if formulario.pedido.is_some() {
            return;
        }
        formulario.pedido = Some(PedidoDaRotina::Apagar);
        let pedido = PedidoDeRotina { credencial: credencial.clone(), abertura: formulario.abertura, revisao: 0 };
        sessao.aviso_do_quadro = None;
        let da_resposta = rotina_id.clone();
        self.em_segundo_plano(
            cx,
            move |api| api.apagar_rotina(&credencial, &rotina_id),
            move |janela, resposta, cx| janela.depois_de_apagar_rotina(&pedido, &da_resposta, resposta, cx),
        );
        cx.notify();
    }

    fn depois_de_apagar_rotina(&mut self, pedido: &PedidoDeRotina, rotina_id: &str, resposta: Result<(), ErroApi>, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao_de(&pedido.credencial) else { return };
        if let Err(erro) = resposta {
            return self.recusa_no_formulario_de_rotina(&pedido.credencial, pedido.abertura, &erro, cx);
        }
        sessao.quadro.tirar_rotina(rotina_id);
        cx.notify();
        if self.formulario_de_rotina_de(&pedido.credencial, pedido.abertura).is_some() {
            self.fechar_formulario_de_rotina(None, cx);
        }
    }

    // --- Desenho --------------------------------------------------------------------------

    /// A tela de rotinas, no lugar do que o quadro mostra: a lista, ou o formulário de uma.
    pub(super) fn desenhar_rotinas(sessao: &SessaoAberta, rotinas: &TelaDeRotinas, cx: &mut Context<Self>) -> gpui::Div {
        if let Some(formulario) = &rotinas.formulario {
            return Self::desenhar_formulario_de_rotina(sessao, rotinas, formulario, cx);
        }
        let agora = agora();
        let sem_rotinas = sessao.quadro.tem_rotinas() == Some(false);
        let linhas: Vec<_> = sessao
            .quadro
            .rotinas()
            .iter()
            .enumerate()
            .map(|(indice, rotina)| {
                let abrir = rotina.id.clone();
                let onde = sessao.quadro.ambiente(&rotina.ambiente_id).map(|ambiente| ambiente.nome.clone()).unwrap_or_default();
                let cor_do_estado = if rotina.ligada { tema::texto_forte() } else { tema::texto_apagado() };
                div()
                    .id(("rotina", indice))
                    .debug_selector(move || format!("rotina-{indice}"))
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_color(tema::texto_forte()).child(rotina.titulo.clone()))
                            .child(texto_pequeno(format!("{} · {onde}", frase_do_horario(rotina)), tema::texto_secundario()).truncate()),
                    )
                    .child(
                        texto_pequeno(estado_da_rotina(rotina, agora), cor_do_estado)
                            .flex_none()
                            .max_w(px(240.))
                            .truncate()
                            .debug_selector(move || format!("estado-da-rotina-{indice}")),
                    )
                    .child(Self::botao_de_ligar(rotinas, rotina, ("ligar-rotina", indice), format!("ligar-rotina-{indice}"), cx))
                    .on_click(cx.listener(move |janela, _, _, cx| janela.abrir_formulario_de_rotina(Some(&abrir), cx)))
            })
            .collect();
        let vazia = (linhas.is_empty() && !sem_rotinas).then(|| texto_pequeno("Nenhuma rotina.", tema::texto_secundario()).px_4().pb_2());
        let sem_rotinas = sem_rotinas.then(|| {
            texto_pequeno(SERVIDOR_SEM_ROTINAS, tema::estado_de_aviso()).px_4().pb_2().debug_selector(|| "servidor-sem-rotinas".into())
        });
        let nova = (sessao.quadro.tem_rotinas() == Some(true)).then(|| {
            botao("nova-rotina", "Nova rotina", true)
                .flex_none()
                .debug_selector(|| "nova-rotina".into())
                .on_click(cx.listener(|janela, _, _, cx| janela.abrir_formulario_de_rotina(None, cx)))
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "rotinas-da-tela".into())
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
                            .child("Rotinas"),
                    )
                    .children(nova)
                    .child(
                        botao("fechar-rotinas", "Fechar", false)
                            .flex_none()
                            .debug_selector(|| "fechar-rotinas".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_rotinas(cx))),
                    ),
            )
            .child(
                texto_pequeno(
                    "Uma tarefa que se repete: no horário, a rotina a cria em Pronta, e a fila faz o resto.",
                    tema::texto_apagado(),
                )
                .px_4()
                .pb_2(),
            )
            .children(sem_rotinas)
            .children(vazia)
            .child(
                div()
                    .id("lista-de-rotinas")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(linhas),
            )
    }

    /// O botão de ligar ou desligar uma rotina: diz o que o clique faz, e espera enquanto o pedido
    /// dela não volta.
    fn botao_de_ligar(
        rotinas: &TelaDeRotinas,
        rotina: &Rotina,
        id: impl Into<gpui::ElementId>,
        seletor: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let rotulo = match (rotinas.ligando.contains(&rotina.id), rotina.ligada) {
            (true, true) => "Desligando…",
            (true, false) => "Ligando…",
            (false, true) => "Desligar",
            (false, false) => "Ligar",
        };
        let rotina_id = rotina.id.clone();
        botao(id, rotulo, false).flex_none().debug_selector(move || seletor).on_click(cx.listener(move |janela, _, _, cx| {
            cx.stop_propagation();
            janela.alternar_rotina(&rotina_id, cx);
        }))
    }

    /// O formulário de rotina: o título, o corpo, que rola, e os botões; na rotina que existe, o
    /// estado dela, "Ligar" e "Rodar agora", e o histórico embaixo.
    fn desenhar_formulario_de_rotina(
        sessao: &SessaoAberta,
        rotinas: &TelaDeRotinas,
        formulario: &FormularioDeRotina,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let erros = formulario.erros(cx);
        let erro_do_horario = erros.horario();
        let aviso_da_lista = |erro: Option<String>, seletor: &'static str| {
            erro.map(|erro| texto_pequeno(erro, tema::estado_de_erro()).debug_selector(move || seletor.into()))
        };
        let titulo: SharedString = match &formulario.rotina {
            Some(rotina) => format!("Editar {}", rotina.titulo).into(),
            None => "Nova rotina".into(),
        };
        // A rotina como o quadro a tem agora: ligar e disparar a mudam sem passar pelo formulário.
        let no_quadro = formulario.rotina.as_ref().and_then(|rotina| sessao.quadro.rotina(&rotina.id));
        let catalogo = sessao.catalogo.as_ref();

        let lista = |rotulo: &'static str, itens: Vec<gpui::Stateful<gpui::Div>>, explicacao: Option<&'static str>, erro| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(rotulo_do_campo(rotulo))
                .child(div().flex().flex_wrap().gap_2().children(itens))
                .children(explicacao.map(|explicacao| texto_pequeno(explicacao, tema::texto_apagado()).whitespace_normal()))
                .children(erro)
        };

        let ambientes = sessao
            .quadro
            .ambientes()
            .iter()
            .enumerate()
            .map(|(indice, ambiente)| {
                let ambiente_id = ambiente.id.clone();
                opcao_da_lista(
                    ("rotina-ambiente", indice),
                    format!("rotina-ambiente-{indice}"),
                    ambiente.nome.clone(),
                    ambiente.id == formulario.ambiente_id,
                )
                .on_click(cx.listener(move |janela, _, _, cx| {
                    let ambiente_id = ambiente_id.clone();
                    janela.escolher_na_rotina(move |formulario| formulario.ambiente_id = ambiente_id, cx);
                }))
            })
            .collect();
        let ambiente = lista(
            "Ambiente",
            ambientes,
            Some("O quadro em que a tarefa nasce."),
            aviso_da_lista(erros.ambiente, "aviso-do-ambiente-da-rotina"),
        );

        let bot = if sessao.bots.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(rotulo_do_campo("Bot"))
                .child(div().text_color(tema::estado_de_aviso()).debug_selector(|| "rotina-sem-bot".into()).child("Crie um bot primeiro."))
        } else {
            let bots = sessao
                .bots
                .iter()
                .enumerate()
                .map(|(indice, bot)| {
                    let bot_id = bot.id.clone();
                    opcao_da_lista(
                        ("rotina-bot", indice),
                        format!("rotina-bot-{indice}"),
                        rotulo_do_bot(catalogo, bot),
                        bot.id == formulario.bot_id,
                    )
                    .on_click(cx.listener(move |janela, _, _, cx| {
                        let bot_id = bot_id.clone();
                        janela.escolher_na_rotina(move |formulario| formulario.bot_id = bot_id, cx);
                    }))
                })
                .collect();
            lista("Bot", bots, None, aviso_da_lista(erros.bot, "aviso-do-bot-da-rotina"))
                // A rotina roda sem ninguém digitar: o acesso do bot pesa mais aqui.
                .child(
                    texto_pequeno(AVISO_DO_ACESSO, tema::estado_de_aviso()).whitespace_normal().debug_selector(|| "aviso-do-acesso".into()),
                )
        };

        let sem_template = std::iter::once((None, "Sem template".to_owned()));
        let com_template = sessao.quadro.templates().iter().map(|template| (Some(template.id.clone()), template.nome.clone()));
        let templates = sem_template
            .chain(com_template)
            .enumerate()
            .map(|(indice, (template_id, nome))| {
                let marcado = template_id == formulario.template_id;
                opcao_da_lista(("rotina-template", indice), format!("rotina-template-{indice}"), nome, marcado).on_click(cx.listener(
                    move |janela, _, _, cx| {
                        let template_id = template_id.clone();
                        janela.escolher_na_rotina(move |formulario| formulario.template_id = template_id, cx);
                    },
                ))
            })
            .collect();
        let template = lista("Template", templates, None, aviso_da_lista(erros.template, "aviso-do-template-da-rotina"));

        let prioridades = PRIORIDADES
            .iter()
            .map(|(valor, rotulo)| {
                let valor = *valor;
                opcao_da_lista(
                    ("rotina-prioridade", usize::try_from(valor).unwrap_or_default()),
                    format!("rotina-prioridade-{valor}"),
                    *rotulo,
                    valor == formulario.prioridade,
                )
                .on_click(
                    cx.listener(move |janela, _, _, cx| janela.escolher_na_rotina(move |formulario| formulario.prioridade = valor, cx)),
                )
            })
            .collect();
        let prioridade = lista("Prioridade", prioridades, None, aviso_da_lista(erros.prioridade, "aviso-da-prioridade-da-rotina"));

        // A frequência que este app não conhece aparece marcada e como veio, na frente das outras.
        let desconhecida = frequencia_do_valor(&formulario.frequencia).is_none().then(|| {
            opcao_da_lista(
                "rotina-frequencia-desconhecida",
                "rotina-frequencia-desconhecida".to_owned(),
                rotulo_da_frequencia(&formulario.frequencia).to_owned(),
                true,
            )
            .cursor_default()
        });
        let frequencias = desconhecida
            .into_iter()
            .chain(FREQUENCIAS.iter().enumerate().map(|(indice, (frequencia, rotulo))| {
                let valor = valor_da_frequencia(*frequencia);
                let toda_semana = *frequencia == FrequenciaDeRotina::TodaSemana;
                opcao_da_lista(
                    ("rotina-frequencia", indice),
                    format!("rotina-frequencia-{indice}"),
                    *rotulo,
                    valor == formulario.frequencia,
                )
                .on_click(cx.listener(move |janela, _, _, cx| {
                    let valor = valor.clone();
                    janela.escolher_na_rotina(
                        move |formulario| {
                            formulario.frequencia = valor;
                            // O dia vale só, e sempre, em toda semana: a escolha dele aparece com ela.
                            formulario.dia_da_semana = if toda_semana { formulario.dia_da_semana.or(Some(1)) } else { None };
                        },
                        cx,
                    );
                }))
            }))
            .collect();
        let frequencia = lista("Frequência", frequencias, None, aviso_da_lista(erros.frequencia, "aviso-da-frequencia-da-rotina"));

        let de_hora_em_hora = frequencia_do_valor(&formulario.frequencia) == Some(FrequenciaDeRotina::DeHoraEmHora);
        let horario = campo_com_aviso(
            "Horário",
            &formulario.horario,
            Some(if de_hora_em_hora { AJUDA_DO_MINUTO } else { "HH:MM, de 00:00 a 23:59, no fuso abaixo." }),
            erro_do_horario,
            "aviso-do-horario-da-rotina",
        );
        let dia = (formulario.dia_da_semana.is_some() || erros.dia_da_semana.is_some()).then(|| {
            let dias = DIAS_DA_SEMANA
                .iter()
                .enumerate()
                .map(|(indice, nome)| {
                    let dia = i64::try_from(indice).unwrap_or_default();
                    opcao_da_lista(("rotina-dia", indice), format!("rotina-dia-{indice}"), *nome, formulario.dia_da_semana == Some(dia))
                        .on_click(cx.listener(move |janela, _, _, cx| {
                            janela.escolher_na_rotina(move |formulario| formulario.dia_da_semana = Some(dia), cx);
                        }))
                })
                .collect();
            lista("Dia da semana", dias, None, aviso_da_lista(erros.dia_da_semana, "aviso-do-dia-da-rotina"))
        });
        let fuso = campo_com_aviso(
            "Fuso",
            &formulario.fuso,
            Some("Como na base de fusos: America/Sao_Paulo, Europe/Lisbon, UTC."),
            erros.fuso,
            "aviso-do-fuso-da-rotina",
        );

        let salvando = formulario.pedido == Some(PedidoDaRotina::Salvar);
        // Só a rotina que existe se liga, roda e se apaga. Ligar e rodar agora agem sobre a rotina
        // como o servidor a tem, e ficam no alto, junto do estado dela; apagar fica com o salvar.
        let da_rotina = no_quadro.map(|rotina| {
            let rodar = if formulario.pedido == Some(PedidoDaRotina::Rodar) { "Rodando…" } else { "Rodar agora" };
            let apagar = if formulario.pedido == Some(PedidoDaRotina::Apagar) { "Apagando…" } else { "Apagar rotina" };
            (
                Self::botao_de_ligar(rotinas, rotina, "ligar-rotina", "ligar-rotina".to_owned(), cx),
                botao("rodar-rotina", rodar, false)
                    .debug_selector(|| "rodar-rotina".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.rodar_rotina(cx))),
                botao("apagar-rotina", apagar, false)
                    .debug_selector(|| "apagar-rotina".into())
                    .on_click(cx.listener(|janela, _, _, cx| janela.apagar_rotina(cx))),
            )
        });
        let (ligar, rodar, apagar) = match da_rotina {
            Some((ligar, rodar, apagar)) => (Some(ligar), Some(rodar), Some(apagar)),
            None => (None, None, None),
        };
        let estado = no_quadro.map(|rotina| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    texto_pequeno(estado_da_rotina(rotina, agora()), tema::texto_secundario())
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "estado-da-rotina".into()),
                )
                .children(ligar)
                .children(rodar)
        });

        let corpo = div()
            .w_full()
            .max_w(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .children(estado)
            .child(campo_com_aviso("Título", &formulario.titulo, Some("Enter salva."), erros.titulo, "aviso-do-titulo-da-rotina"))
            .child(campo_com_aviso(
                "Descrição",
                &formulario.descricao,
                Some("Enter quebra a linha. Para salvar, use o botão, ou Enter no título."),
                erros.descricao,
                "aviso-da-descricao-da-rotina",
            ))
            .child(ambiente)
            .child(bot)
            .children(sessao.bots.iter().find(|b| b.id==formulario.bot_id)
                .and_then(|b|b.especialidade.as_ref()).filter(|p|p.funcao=="agenda").map(|_|texto_pequeno(
                    "Agendador · Escolha Sem template e configure o canal deste ambiente. Ao ligar, a rotina fixa os responsáveis. Só as etapas seguintes usam IA.",
                    tema::estado_de_aviso()).whitespace_normal()))
            .child(template)
            .child(prioridade)
            .child(frequencia)
            .child(horario)
            .children(dia)
            .child(fuso)
            .child(texto_pequeno(AJUDA_DA_ROTINA, tema::texto_apagado()).whitespace_normal().debug_selector(|| "ajuda-da-rotina".into()))
            .children(Self::desenhar_aviso_do_quadro(sessao))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        botao("salvar-rotina", if salvando { "Salvando…" } else { "Salvar" }, true)
                            .debug_selector(|| "salvar-rotina".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.salvar_rotina(cx))),
                    )
                    .child(
                        botao("cancelar-rotina", "Cancelar", false)
                            .debug_selector(|| "cancelar-rotina".into())
                            .on_click(cx.listener(|janela, _, _, cx| janela.fechar_formulario_de_rotina(None, cx))),
                    )
                    .children(apagar),
            )
            .children(formulario.rotina.as_ref().map(|_| Self::desenhar_historico(&formulario.historico)));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .debug_selector(|| "formulario-de-rotina".into())
            .child(div().px_4().py_3().truncate().text_color(tema::texto_forte()).font_weight(gpui::FontWeight::SEMIBOLD).child(titulo))
            .child(div().id("formulario-de-rotina-corpo").flex_1().min_h_0().overflow_y_scroll().px_4().pb_4().child(corpo))
    }

    /// O histórico da rotina: os disparos, do mais novo ao mais antigo, com o que deu cada um.
    fn desenhar_historico(historico: &Historico) -> gpui::Div {
        let agora = agora();
        let conteudo = match historico.carga {
            Carga::Carregando if historico.execucoes.is_empty() => vec![texto_pequeno("Carregando…", tema::texto_secundario())],
            Carga::Falhou => vec![texto_pequeno("Não deu para buscar o histórico.", tema::estado_de_erro())],
            _ if historico.execucoes.is_empty() => vec![texto_pequeno("A rotina ainda não disparou.", tema::texto_secundario())],
            _ => historico
                .execucoes
                .iter()
                .enumerate()
                .map(|(indice, execucao)| {
                    texto_pequeno(linha_da_execucao(execucao, agora), tema::texto_secundario())
                        .debug_selector(move || format!("execucao-{indice}"))
                })
                .collect(),
        };
        div()
            .pt_2()
            .flex()
            .flex_col()
            .gap_1()
            .debug_selector(|| "historico-da-rotina".into())
            .child(rotulo_do_campo("Histórico"))
            .children(conteudo)
    }
}
