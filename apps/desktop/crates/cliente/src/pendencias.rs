//! O que espera a pessoa, em todos os bots e ambientes: a lista "Precisa de você".
//!
//! A lista não tem estado próprio. Ela sai, a cada vez que é pedida, do que o app já guarda e já
//! mantém em dia pelo fluxo: os pedidos de aprovação pendentes (`Aprovacoes`) e as tarefas e a
//! esteira (`Quadro`). Assim ela nunca diz outra coisa que o cartão, a conversa e o quadro, e não
//! pede regra de corrida nova. A rota `GET /v1/pendencias` diz o mesmo do lado do servidor; o
//! teste de contrato confere que as duas batem.
//!
//! A regra de quando uma tarefa espera a pessoa é `pendencia_da_tarefa`, testada contra a tabela
//! comum `packages/core/casos/pendencia-da-tarefa.json`, a mesma do contrato e do servidor. Quem a
//! tarefa espera em Revisão continua saindo de `quadro::espera_na_revisao`.
//!
//! A lista não decide nada: cada linha só diz aonde levar a pessoa. E não leva o resumo de um
//! pedido nem a ferramenta dele: a ação inteira é lida no cartão.

use std::cmp::Reverse;

use crate::aprovacoes::Aprovacoes;
use crate::contrato::{Aprovacao, Bot, ColunaDaTarefa, Evento, Pendencia, Tarefa};
use crate::quadro::{BOT_DESCONHECIDO, EfeitoNoQuadro, EsperaNaRevisao, Quadro, espera_na_revisao, rotulo_do_desfecho_da_tarefa};

/// Os tipos de pendência que o app conhece. No contrato o tipo é texto: o que o app não conhece
/// fica de fora, e o app antigo segue funcionando com um servidor mais novo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TipoDePendencia {
    /// Um pedido de aprovação pendente, da conversa de um bot ou de uma tarefa.
    Aprovacao,
    /// A esteira parou depois de uma partida do servidor e espera alguém retomar.
    EsteiraParada,
    /// Uma tarefa em Revisão cuja revisão parou na pessoa.
    Revisao,
    /// Uma tarefa em Falhou, não arquivada.
    Falhou,
}

impl TipoDePendencia {
    /// O tipo pelo texto do contrato; `None` para o que este app não conhece.
    pub fn do_contrato(tipo: &str) -> Option<Self> {
        match tipo {
            "aprovacao" => Some(Self::Aprovacao),
            "esteira_parada" => Some(Self::EsteiraParada),
            "revisao" => Some(Self::Revisao),
            "falhou" => Some(Self::Falhou),
            _ => None,
        }
    }

    /// O texto do tipo no contrato.
    pub fn valor(self) -> &'static str {
        match self {
            Self::Aprovacao => "aprovacao",
            Self::EsteiraParada => "esteira_parada",
            Self::Revisao => "revisao",
            Self::Falhou => "falhou",
        }
    }

    /// O nome curto do tipo, na linha da lista.
    pub fn rotulo(self) -> &'static str {
        match self {
            Self::Aprovacao => "aprovação",
            Self::EsteiraParada => "fila parada",
            Self::Revisao => "revisão",
            Self::Falhou => "falhou",
        }
    }
}

/// Se a tarefa é uma pendência, e de que tipo: em Falhou, toda tarefa; em Revisão, a que espera a
/// pessoa; arquivada, nenhuma.
pub fn pendencia_da_tarefa(tarefa: &Tarefa) -> Option<TipoDePendencia> {
    if tarefa.arquivada_em.is_some() {
        return None;
    }
    match tarefa.coluna {
        ColunaDaTarefa::Falhou => Some(TipoDePendencia::Falhou),
        ColunaDaTarefa::Revisao if espera_na_revisao(tarefa) == Some(EsperaNaRevisao::APessoa) => Some(TipoDePendencia::Revisao),
        _ => None,
    }
}

/// A tarefa está no quadro e espera a pessoa em Revisão agora. É o que mantém o aviso do sistema
/// da revisão: quando deixa de valer, o aviso é recolhido.
pub fn espera_a_pessoa_na_revisao(quadro: &Quadro, tarefa_id: &str) -> bool {
    quadro.tarefa(tarefa_id).is_some_and(|tarefa| pendencia_da_tarefa(tarefa) == Some(TipoDePendencia::Revisao))
}

/// Os ids de uma pendência, como a rota os manda: cada um é `None` quando não há.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ids {
    pub bot_id: Option<String>,
    pub tarefa_id: Option<String>,
    pub ambiente_id: Option<String>,
    pub aprovacao_id: Option<String>,
}

impl Ids {
    /// Os ids de uma pendência da rota.
    pub fn da_pendencia(pendencia: &Pendencia) -> Self {
        Self {
            bot_id: pendencia.bot_id.clone(),
            tarefa_id: pendencia.tarefa_id.clone(),
            ambiente_id: pendencia.ambiente_id.clone(),
            aprovacao_id: pendencia.aprovacao_id.clone(),
        }
    }
}

/// Aonde o clique numa linha leva a pessoa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destino {
    /// A conversa do bot, onde está o cartão do pedido.
    Conversa { bot_id: String },
    /// A tarefa aberta, no quadro do ambiente dela. Se a linha é de um pedido, o cartão dele vem
    /// para a tela. Sem a tarefa, a pessoa vai à conversa do bot.
    Tarefa { tarefa_id: String, bot_id: String, aprovacao_id: Option<String> },
    /// O quadro de um ambiente: é onde está o "Retomar" da fila parada.
    Quadro { ambiente_id: String },
    /// Não há aonde ir: a fila parada num servidor sem ambiente nenhum.
    Nenhum,
}

/// Uma linha da lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linha {
    pub tipo: TipoDePendencia,
    pub ids: Ids,
    /// A primeira linha: quem pede, ou o título da tarefa.
    pub titulo: String,
    /// A segunda: onde, e o que a tarefa espera.
    pub detalhe: String,
    pub destino: Destino,
}

/// O nome do bot na lista de bots do app, ou o do bot desconhecido, como no cartão do quadro.
fn nome_do_bot<'a>(bots: &'a [Bot], bot_id: &str) -> &'a str {
    bots.iter().find(|bot| bot.id == bot_id).map_or(BOT_DESCONHECIDO, |bot| bot.nome.as_str())
}

fn linha_do_pedido(aprovacao: &Aprovacao, quadro: &Quadro, bots: &[Bot]) -> Linha {
    let titulo = format!("{} pede aprovação", nome_do_bot(bots, &aprovacao.bot_id));
    let tarefa = aprovacao.tarefa_id.as_deref().and_then(|tarefa_id| quadro.tarefa(tarefa_id));
    let ids = Ids {
        bot_id: Some(aprovacao.bot_id.clone()),
        tarefa_id: aprovacao.tarefa_id.clone(),
        ambiente_id: tarefa.map(|tarefa| tarefa.ambiente_id.clone()),
        aprovacao_id: Some(aprovacao.id.clone()),
    };
    let (detalhe, destino) = match (&aprovacao.tarefa_id, tarefa) {
        (None, _) => ("Na conversa do bot.".to_owned(), Destino::Conversa { bot_id: aprovacao.bot_id.clone() }),
        (Some(tarefa_id), tarefa) => {
            let detalhe = match tarefa {
                Some(tarefa) => {
                    let mut detalhe = format!("Na tarefa “{}”", tarefa.titulo);
                    if let Some(ambiente) = quadro.ambiente(&tarefa.ambiente_id) {
                        detalhe.push_str(" · ");
                        detalhe.push_str(&ambiente.nome);
                    }
                    detalhe
                }
                None => "Numa tarefa.".to_owned(),
            };
            let destino = Destino::Tarefa {
                tarefa_id: tarefa_id.clone(),
                bot_id: aprovacao.bot_id.clone(),
                aprovacao_id: Some(aprovacao.id.clone()),
            };
            (detalhe, destino)
        }
    };
    Linha { tipo: TipoDePendencia::Aprovacao, ids, titulo, detalhe, destino }
}

/// Aonde leva a linha da fila parada: o quadro em que está a próxima tarefa que a fila pegaria, que
/// é a que está presa; sem tarefa em Pronta, o primeiro ambiente; sem ambiente, lugar nenhum.
fn destino_da_fila_parada(quadro: &Quadro) -> Destino {
    let proxima = quadro
        .tarefas()
        .iter()
        .filter(|tarefa| tarefa.coluna == ColunaDaTarefa::Pronta)
        .min_by_key(|tarefa| (Reverse(tarefa.prioridade), tarefa.pronta_em, &tarefa.id));
    let ambiente =
        proxima.map(|tarefa| tarefa.ambiente_id.clone()).or_else(|| quadro.ambientes().first().map(|ambiente| ambiente.id.clone()));
    match ambiente {
        Some(ambiente_id) if quadro.ambiente(&ambiente_id).is_some() => Destino::Quadro { ambiente_id },
        _ => Destino::Nenhum,
    }
}

fn linha_da_tarefa(tipo: TipoDePendencia, tarefa: &Tarefa, quadro: &Quadro, bots: &[Bot]) -> Linha {
    let estado = match tipo {
        TipoDePendencia::Revisao => "espera a sua revisão",
        _ => tarefa.desfecho.as_deref().map_or("falhou", rotulo_do_desfecho_da_tarefa),
    };
    let mut partes = vec![estado, nome_do_bot(bots, &tarefa.bot_id)];
    if let Some(ambiente) = quadro.ambiente(&tarefa.ambiente_id) {
        partes.push(&ambiente.nome);
    }
    Linha {
        tipo,
        ids: Ids {
            bot_id: Some(tarefa.bot_id.clone()),
            tarefa_id: Some(tarefa.id.clone()),
            ambiente_id: Some(tarefa.ambiente_id.clone()),
            aprovacao_id: None,
        },
        titulo: tarefa.titulo.clone(),
        detalhe: partes.join(" · "),
        destino: Destino::Tarefa { tarefa_id: tarefa.id.clone(), bot_id: tarefa.bot_id.clone(), aprovacao_id: None },
    }
}

/// Tudo o que espera a pessoa, na ordem da rota do servidor: os pedidos de aprovação, a fila
/// parada, as tarefas em Revisão que esperam a pessoa e as tarefas em Falhou; em cada tipo, da que
/// espera há mais tempo em diante. O pedido conta da criação; a tarefa, da última mudança
/// (`atualizada_em`), que o app tem no lugar da última passagem, que só o servidor sabe. O id
/// desempata.
pub fn lista(aprovacoes: &Aprovacoes, quadro: &Quadro, bots: &[Bot]) -> Vec<Linha> {
    let mut linhas: Vec<Linha> = aprovacoes.pendentes().into_iter().map(|aprovacao| linha_do_pedido(aprovacao, quadro, bots)).collect();
    if quadro.andando() == Some(false) {
        linhas.push(Linha {
            tipo: TipoDePendencia::EsteiraParada,
            ids: Ids::default(),
            titulo: "A fila está parada".to_owned(),
            detalhe: "Nenhuma tarefa em Pronta começa até alguém retomar a fila.".to_owned(),
            destino: destino_da_fila_parada(quadro),
        });
    }
    for tipo in [TipoDePendencia::Revisao, TipoDePendencia::Falhou] {
        let mut do_tipo: Vec<&Tarefa> = quadro.tarefas().iter().filter(|tarefa| pendencia_da_tarefa(tarefa) == Some(tipo)).collect();
        do_tipo.sort_by_key(|tarefa| (tarefa.atualizada_em, &tarefa.id));
        linhas.extend(do_tipo.into_iter().map(|tarefa| linha_da_tarefa(tipo, tarefa, quadro, bots)));
    }
    linhas
}

/// Aplica um evento do fluxo ao quadro, como `Quadro::aplicar_evento`, e diz também se, com ele,
/// uma tarefa que o app já conhecia passou a esperar a pessoa em Revisão: é o momento do aviso do
/// sistema. A tarefa que já esperava e foi salva de novo, a que o app não conhecia e o evento que
/// o quadro descarta não dizem nada.
pub fn aplicar_evento_vendo_a_revisao(quadro: &mut Quadro, evento: &Evento) -> (EfeitoNoQuadro, Option<String>) {
    let antes = match evento {
        Evento::TarefaSalva { tarefa } => quadro.tarefa(&tarefa.id).map(|guardada| (guardada.id.clone(), pendencia_da_tarefa(guardada))),
        _ => None,
    };
    let efeito = quadro.aplicar_evento(evento);
    let passou = antes.and_then(|(tarefa_id, antes)| {
        (antes != Some(TipoDePendencia::Revisao) && espera_a_pessoa_na_revisao(quadro, &tarefa_id)).then_some(tarefa_id)
    });
    (efeito, passou)
}

#[cfg(test)]
mod testes {
    use serde::Deserialize;

    use super::*;
    use crate::contrato::{Ambiente, AprovacaoEstado, Esteira, GastoDaTarefa};
    use crate::quadro::Foto;

    const AMBIENTE: &str = "amb0000000000001";
    const OUTRO_AMBIENTE: &str = "amb0000000000002";
    const BOT: &str = "bot0000000000001";
    const OUTRO_BOT: &str = "bot0000000000002";

    // --- A tabela comum ---------------------------------------------------------------------

    #[derive(Deserialize)]
    struct Caso {
        caso: String,
        coluna: ColunaDaTarefa,
        desfecho: Option<String>,
        arquivada: bool,
        pendencia: Option<String>,
    }

    #[derive(Deserialize)]
    struct Tabela {
        casos: Vec<Caso>,
    }

    /// Quem diverge da tabela, diverge do contrato e do servidor.
    #[test]
    fn segue_a_mesma_tabela_do_contrato_e_do_servidor() {
        let texto = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/core/casos/pendencia-da-tarefa.json"));
        let Tabela { casos } = serde_json::from_str(texto).expect("tabela de casos");
        assert!(casos.len() >= 18, "a tabela encolheu: {} casos", casos.len());
        for caso in casos {
            let tarefa = Tarefa { desfecho: caso.desfecho.clone(), arquivada_em: caso.arquivada.then_some(99), ..tarefa(1, caso.coluna) };
            let obtida = pendencia_da_tarefa(&tarefa).map(TipoDePendencia::valor);
            assert_eq!(obtida, caso.pendencia.as_deref(), "caso: {}", caso.caso);
        }
    }

    #[test]
    fn o_tipo_vai_e_volta_pelo_texto_do_contrato_e_o_desconhecido_fica_de_fora() {
        for tipo in [TipoDePendencia::Aprovacao, TipoDePendencia::EsteiraParada, TipoDePendencia::Revisao, TipoDePendencia::Falhou] {
            assert_eq!(TipoDePendencia::do_contrato(tipo.valor()), Some(tipo));
        }
        assert_eq!(TipoDePendencia::do_contrato("rotina_perdida"), None);
    }

    // --- Apoio ------------------------------------------------------------------------------

    fn ambiente(id: &str, nome: &str) -> Ambiente {
        Ambiente { id: id.into(), nome: nome.into(), criado_em: 1, atualizado_em: 1 }
    }

    fn bot(id: &str, nome: &str) -> Bot {
        Bot {
            id: id.into(),
            nome: nome.into(),
            instrucoes: String::new(),
            modelo: None,
            motor: "claude-code".into(),
            esforco: None,
            cor: None,
            acesso: None,
            criado_em: 1,
            atualizado_em: 1,
            especialidade: None,
            turno_ativo: false,
            tarefa_ativa: None,
            servicos_google: None,
        }
    }

    fn id_da_tarefa(n: u64) -> String {
        format!("tarefa{n:010}")
    }

    fn tarefa(n: u64, coluna: ColunaDaTarefa) -> Tarefa {
        Tarefa {
            id: id_da_tarefa(n),
            ambiente_id: AMBIENTE.into(),
            bot_id: BOT.into(),
            template_id: None,
            titulo: format!("tarefa {n}"),
            descricao: String::new(),
            prioridade: 1,
            coluna,
            desfecho: None,
            tentativas: 1,
            gasto: GastoDaTarefa::default(),
            pronta_em: None,
            arquivada_em: None,
            criada_em: n,
            atualizada_em: n,
            canal: None,
            rotina_id: None,
        }
    }

    fn com_desfecho(desfecho: &str, tarefa: Tarefa) -> Tarefa {
        Tarefa { desfecho: Some(desfecho.into()), ..tarefa }
    }

    fn pedido(n: u64, bot_id: &str, tarefa_id: Option<String>, criada_em: u64) -> Aprovacao {
        Aprovacao {
            id: format!("apr{n:013}"),
            bot_id: bot_id.into(),
            mensagem_id: format!("msg{n:013}"),
            ferramenta: "Bash".into(),
            resumo: "rm -rf segredo".into(),
            estado: AprovacaoEstado::Pendente,
            criada_em,
            resolvida_em: None,
            tarefa_id,
        }
    }

    fn quadro_com(ambientes: Vec<Ambiente>, tarefas: Vec<Tarefa>, andando: bool) -> Quadro {
        let mut quadro = Quadro::default();
        let revisao = quadro.revisao();
        let foto = Foto::Pronta { ambientes, tarefas, templates: Vec::new(), rotinas: Some(Vec::new()), esteira: Esteira { andando } };
        assert!(quadro.aplicar_foto(foto, revisao));
        quadro
    }

    fn aprovacoes_com(pedidos: Vec<Aprovacao>) -> Aprovacoes {
        let mut aprovacoes = Aprovacoes::default();
        for pedido in pedidos {
            aprovacoes.aplicar_evento(pedido);
        }
        aprovacoes
    }

    fn tipos(linhas: &[Linha]) -> Vec<TipoDePendencia> {
        linhas.iter().map(|linha| linha.tipo).collect()
    }

    // --- A lista ----------------------------------------------------------------------------

    #[test]
    fn os_quatro_tipos_vem_na_ordem_da_rota_e_em_cada_tipo_do_mais_antigo_em_diante() {
        use TipoDePendencia::{Aprovacao, EsteiraParada, Falhou, Revisao};
        let tarefas = vec![
            com_desfecho("falhou", Tarefa { atualizada_em: 50, ..tarefa(1, ColunaDaTarefa::Falhou) }),
            com_desfecho("parada", Tarefa { atualizada_em: 40, ..tarefa(2, ColunaDaTarefa::Falhou) }),
            com_desfecho("revisao_sem_acordo", Tarefa { atualizada_em: 30, ..tarefa(3, ColunaDaTarefa::Revisao) }),
            com_desfecho("revisao_sem_decisao", Tarefa { atualizada_em: 20, ..tarefa(4, ColunaDaTarefa::Revisao) }),
            // A que espera o juiz, a que roda e a que está no Backlog não esperam a pessoa.
            com_desfecho("completa", tarefa(5, ColunaDaTarefa::Revisao)),
            tarefa(6, ColunaDaTarefa::Rodando),
            tarefa(7, ColunaDaTarefa::Backlog),
        ];
        let quadro = quadro_com(vec![ambiente(AMBIENTE, "Casa")], tarefas, false);
        let aprovacoes = aprovacoes_com(vec![pedido(2, BOT, None, 20), pedido(1, BOT, Some(id_da_tarefa(6)), 10)]);
        let linhas = lista(&aprovacoes, &quadro, &[bot(BOT, "Scout")]);
        assert_eq!(tipos(&linhas), [Aprovacao, Aprovacao, EsteiraParada, Revisao, Revisao, Falhou, Falhou]);
        let ids: Vec<Option<&str>> = linhas.iter().map(|linha| linha.ids.tarefa_id.as_deref()).collect();
        let (seis, quatro, tres, dois, um) = (id_da_tarefa(6), id_da_tarefa(4), id_da_tarefa(3), id_da_tarefa(2), id_da_tarefa(1));
        assert_eq!(
            ids,
            [Some(seis.as_str()), None, None, Some(quatro.as_str()), Some(tres.as_str()), Some(dois.as_str()), Some(um.as_str())]
        );
    }

    #[test]
    fn a_lista_vazia_quando_nada_espera_a_pessoa_e_a_fila_anda_ou_ainda_nao_se_sabe() {
        let quadro = quadro_com(vec![ambiente(AMBIENTE, "Casa")], vec![tarefa(1, ColunaDaTarefa::Pronta)], true);
        assert!(lista(&Aprovacoes::default(), &quadro, &[]).is_empty());
        assert!(lista(&Aprovacoes::default(), &Quadro::default(), &[]).is_empty(), "sem foto, não se sabe se a fila anda");
    }

    #[test]
    fn o_pedido_da_conversa_leva_a_conversa_e_o_de_uma_tarefa_leva_a_tarefa_com_o_cartao() {
        let quadro = quadro_com(
            vec![ambiente(AMBIENTE, "Casa")],
            vec![Tarefa { titulo: "Ler o log".into(), ..tarefa(1, ColunaDaTarefa::Rodando) }],
            true,
        );
        let da_conversa = pedido(1, BOT, None, 10);
        let da_tarefa = pedido(2, OUTRO_BOT, Some(id_da_tarefa(1)), 20);
        let linhas = lista(&aprovacoes_com(vec![da_conversa.clone(), da_tarefa.clone()]), &quadro, &[bot(BOT, "Scout")]);

        assert_eq!(linhas[0].titulo, "Scout pede aprovação");
        assert_eq!(linhas[0].detalhe, "Na conversa do bot.");
        assert_eq!(linhas[0].destino, Destino::Conversa { bot_id: BOT.into() });
        assert_eq!(
            linhas[0].ids,
            Ids { bot_id: Some(BOT.into()), tarefa_id: None, ambiente_id: None, aprovacao_id: Some(da_conversa.id.clone()) }
        );

        // O bot que o app não conhece é dito como no cartão do quadro.
        assert_eq!(linhas[1].titulo, "bot desconhecido pede aprovação");
        assert_eq!(linhas[1].detalhe, "Na tarefa “Ler o log” · Casa");
        assert_eq!(
            linhas[1].destino,
            Destino::Tarefa { tarefa_id: id_da_tarefa(1), bot_id: OUTRO_BOT.into(), aprovacao_id: Some(da_tarefa.id.clone()) }
        );
        assert_eq!(linhas[1].ids.ambiente_id.as_deref(), Some(AMBIENTE));

        // O resumo do pedido e a ferramenta nunca saem na lista: a ação inteira é lida no cartão.
        for linha in &linhas {
            assert!(!linha.titulo.contains("rm -rf") && !linha.detalhe.contains("rm -rf") && !linha.detalhe.contains("Bash"));
        }
    }

    #[test]
    fn o_pedido_de_uma_tarefa_que_o_app_nao_conhece_ainda_leva_a_tarefa() {
        let aprovacoes = aprovacoes_com(vec![pedido(1, BOT, Some(id_da_tarefa(9)), 10)]);
        let linhas = lista(&aprovacoes, &Quadro::default(), &[bot(BOT, "Scout")]);
        assert_eq!(linhas[0].detalhe, "Numa tarefa.");
        assert_eq!(linhas[0].ids.ambiente_id, None);
        assert!(matches!(&linhas[0].destino, Destino::Tarefa { tarefa_id, .. } if *tarefa_id == id_da_tarefa(9)));
    }

    #[test]
    fn a_tarefa_diz_o_que_espera_quem_a_roda_e_o_ambiente() {
        let tarefas = vec![
            com_desfecho("revisao_sem_acordo", Tarefa { titulo: "Entregar".into(), ..tarefa(1, ColunaDaTarefa::Revisao) }),
            com_desfecho("aprovacao_expirada", Tarefa { titulo: "Limpar".into(), ..tarefa(2, ColunaDaTarefa::Falhou) }),
            Tarefa { titulo: "Sem desfecho".into(), ambiente_id: OUTRO_AMBIENTE.into(), ..tarefa(3, ColunaDaTarefa::Falhou) },
        ];
        let quadro = quadro_com(vec![ambiente(AMBIENTE, "Casa")], tarefas, true);
        let linhas = lista(&Aprovacoes::default(), &quadro, &[bot(BOT, "Scout")]);
        let textos: Vec<(&str, &str)> = linhas.iter().map(|linha| (linha.titulo.as_str(), linha.detalhe.as_str())).collect();
        assert_eq!(
            textos,
            [
                ("Entregar", "espera a sua revisão · Scout · Casa"),
                ("Limpar", "aprovação vencida · Scout · Casa"),
                // O ambiente que o app não conhece não é escrito.
                ("Sem desfecho", "falhou · Scout"),
            ]
        );
        assert_eq!(linhas[0].destino, Destino::Tarefa { tarefa_id: id_da_tarefa(1), bot_id: BOT.into(), aprovacao_id: None });
        assert_eq!(
            linhas[0].ids,
            Ids { bot_id: Some(BOT.into()), tarefa_id: Some(id_da_tarefa(1)), ambiente_id: Some(AMBIENTE.into()), aprovacao_id: None }
        );
    }

    #[test]
    fn a_fila_parada_leva_ao_quadro_da_proxima_tarefa_ao_primeiro_ambiente_ou_a_lugar_nenhum() {
        let ambientes = vec![ambiente(AMBIENTE, "Casa"), ambiente(OUTRO_AMBIENTE, "Trabalho")];
        // A próxima da fila: a de prioridade maior, e entre iguais a que entrou antes.
        let tarefas = vec![
            Tarefa { pronta_em: Some(1), ..tarefa(1, ColunaDaTarefa::Pronta) },
            Tarefa { pronta_em: Some(5), prioridade: 2, ambiente_id: OUTRO_AMBIENTE.into(), ..tarefa(2, ColunaDaTarefa::Pronta) },
        ];
        let fila = |quadro: &Quadro| {
            let linhas = lista(&Aprovacoes::default(), quadro, &[]);
            assert_eq!(tipos(&linhas), [TipoDePendencia::EsteiraParada]);
            assert_eq!(linhas[0].ids, Ids::default(), "a rota manda a fila parada sem id nenhum");
            linhas[0].destino.clone()
        };
        assert_eq!(fila(&quadro_com(ambientes.clone(), tarefas, false)), Destino::Quadro { ambiente_id: OUTRO_AMBIENTE.into() });
        assert_eq!(fila(&quadro_com(ambientes, Vec::new(), false)), Destino::Quadro { ambiente_id: AMBIENTE.into() });
        assert_eq!(fila(&quadro_com(Vec::new(), Vec::new(), false)), Destino::Nenhum);
    }

    // --- A passagem para a Revisão que espera a pessoa --------------------------------------

    fn salva(tarefa: Tarefa) -> Evento {
        Evento::TarefaSalva { tarefa }
    }

    #[test]
    fn a_tarefa_que_passa_a_esperar_a_pessoa_na_revisao_e_apontada_uma_vez() {
        let na_revisao = com_desfecho("completa", tarefa(1, ColunaDaTarefa::Revisao));
        let mut quadro = quadro_com(vec![ambiente(AMBIENTE, "Casa")], vec![na_revisao.clone()], true);

        // O juiz reprovou vezes demais: a revisão parou na pessoa.
        let parou = com_desfecho("revisao_sem_acordo", Tarefa { atualizada_em: 9, ..na_revisao.clone() });
        let (efeito, passou) = aplicar_evento_vendo_a_revisao(&mut quadro, &salva(parou.clone()));
        assert_eq!(efeito, EfeitoNoQuadro::TarefaAndou(id_da_tarefa(1)));
        assert_eq!(passou, Some(id_da_tarefa(1)));
        assert!(espera_a_pessoa_na_revisao(&quadro, &id_da_tarefa(1)));

        // A edição da que já esperava não aponta de novo.
        let editada = Tarefa { titulo: "outro título".into(), ..parou.clone() };
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &salva(editada)).1, None);

        // A cópia mais velha, que o quadro descarta, também não.
        let velha = Tarefa { tentativas: 0, ..parou.clone() };
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &salva(velha)), (EfeitoNoQuadro::Nada, None));

        // A pessoa aprovou a entrega: a tarefa deixa de esperar, e nada é apontado.
        let concluida = Tarefa { coluna: ColunaDaTarefa::Concluida, ..parou };
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &salva(concluida)).1, None);
        assert!(!espera_a_pessoa_na_revisao(&quadro, &id_da_tarefa(1)));
    }

    #[test]
    fn a_tarefa_que_o_app_nao_conhecia_e_os_outros_eventos_nao_apontam_nada() {
        let mut quadro = quadro_com(vec![ambiente(AMBIENTE, "Casa")], Vec::new(), true);
        let desconhecida = com_desfecho("revisao_sem_decisao", tarefa(1, ColunaDaTarefa::Revisao));
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &salva(desconhecida)).1, None);
        assert!(espera_a_pessoa_na_revisao(&quadro, &id_da_tarefa(1)), "a lista a mostra, só não há aviso");
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &Evento::EsteiraMudou { andando: false }), (EfeitoNoQuadro::Mudou, None));

        // De Rodando para Revisão com o juiz: espera o juiz, não a pessoa.
        let rodando = tarefa(2, ColunaDaTarefa::Rodando);
        aplicar_evento_vendo_a_revisao(&mut quadro, &salva(rodando.clone()));
        let com_o_juiz = com_desfecho("completa", Tarefa { coluna: ColunaDaTarefa::Revisao, ..rodando.clone() });
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &salva(com_o_juiz)).1, None);

        // Sem juiz no servidor, a tarefa vai de Rodando direto a esperar a pessoa: aponta.
        let outra = tarefa(3, ColunaDaTarefa::Rodando);
        aplicar_evento_vendo_a_revisao(&mut quadro, &salva(outra.clone()));
        let sem_juiz = com_desfecho("revisao_sem_decisao", Tarefa { coluna: ColunaDaTarefa::Revisao, ..outra });
        assert_eq!(aplicar_evento_vendo_a_revisao(&mut quadro, &salva(sem_juiz)).1, Some(id_da_tarefa(3)));
    }
}
