//! Regras da equipe e das menções no canal. A ordem do pedido é a do clique em cada membro.

use std::hash::{BuildHasher, RandomState};
use std::time::SystemTime;

use crate::api::ErroApi;
use crate::contrato::{Canal, ConfiguracaoDoCanal, EnvioAoCanal, EtapaDoCanal, PedidoDoCanal, TrechoMemoria, limites};
use crate::quadro::mensagem_da_recusa;

impl Canal {
    pub fn inclui_todos(&self, ordem: &[String]) -> bool {
        ordem.iter().all(|id| self.membros.contains(id))
    }
}

/// O pedido ainda sem confirmação fica aqui para que uma falha de rede não duplique trabalho.
#[derive(Default)]
pub struct CompositorDoCanal {
    pub ordem: Vec<String>,
    pub funcao_inicial: Option<String>,
    enviado: Option<EnvioAoCanal>,
    pub compartilhar: Option<TrechoMemoria>,
}

impl CompositorDoCanal {
    pub fn mencionar(&mut self, bot_id: &str) -> Result<(), String> {
        if let Some(posicao) = self.ordem.iter().position(|id| id == bot_id) {
            self.ordem.remove(posicao);
        } else if self.ordem.len() < limites::ETAPAS_DO_CANAL {
            self.ordem.push(bot_id.to_owned());
        } else {
            return Err(format!("Escolha até {} bots. Clique em um nome marcado para retirá-lo.", limites::ETAPAS_DO_CANAL));
        }
        self.funcao_inicial = None;
        self.compartilhar = None;
        Ok(())
    }

    /// Uma ordem salva (ou sugerida) só vale por inteiro e com os membros atuais.
    pub fn escolher(&mut self, canal: &Canal, ordem: Vec<String>) -> Result<(), String> {
        if ordem.is_empty()
            || ordem.len() > limites::ETAPAS_DO_CANAL
            || !canal.inclui_todos(&ordem)
            || ordem.iter().enumerate().any(|(i, id)| ordem[..i].contains(id))
        {
            return Err("Confira a equipe. A sequência precisa de membros distintos deste canal.".into());
        }
        self.compartilhar = None;
        self.funcao_inicial = None;
        self.ordem = ordem;
        Ok(())
    }

    pub fn preparar(&mut self, texto: &str) -> Result<EnvioAoCanal, String> {
        let texto = texto.trim();
        if texto.is_empty() {
            return Err("Escreva o pedido antes de enviar.".into());
        }
        if self.ordem.is_empty() {
            return Err("Escolha quem faz o pedido clicando em uma menção.".into());
        }
        if let Some(envio) = &self.enviado
            && texto == envio.texto
            && self.ordem == envio.ordem
            && self.compartilhar == envio.compartilhar
        {
            // A função valida uma nova criação. O mesmo trabalho já aceito conserva a chave
            // mesmo se a pessoa refizer manualmente a ordem após perder a confirmação.
            return Ok(EnvioAoCanal { funcao_inicial: self.funcao_inicial.clone(), ..envio.clone() });
        }
        // Cada RandomState tem uma semente própria. A chave só identifica o envio e não dá acesso.
        let chave = format!("{:016x}", RandomState::new().hash_one(SystemTime::now()));
        let envio = EnvioAoCanal {
            funcao_inicial: self.funcao_inicial.clone(),
            compartilhar: self.compartilhar.clone(),
            chave,
            texto: texto.to_owned(),
            ordem: self.ordem.clone(),
        };
        self.enviado = Some(envio.clone());
        Ok(envio)
    }
}

pub fn alternar_membro(equipe: &mut ConfiguracaoDoCanal, bot_id: &str) -> Result<(), String> {
    if let Some(posicao) = equipe.membros.iter().position(|id| id == bot_id) {
        equipe.membros.remove(posicao);
        if equipe.lider_id.as_deref() == Some(bot_id) {
            equipe.lider_id = None;
        }
    } else if equipe.membros.len() < limites::MEMBROS_DO_CANAL {
        equipe.membros.push(bot_id.to_owned());
    } else {
        return Err(format!("O canal comporta até {} membros.", limites::MEMBROS_DO_CANAL));
    }
    Ok(())
}

/// Só a última entrega concluída de toda a sequência oferece repasse e gravação de fluxo.
pub fn entrega(pedido: &PedidoDoCanal) -> Option<&EtapaDoCanal> {
    let ultima = pedido.etapas.last()?;
    (!pedido.parado && pedido.bloqueio.is_none() && pedido.etapas.len() == pedido.ordem.len() && ultima.coluna == "concluida")
        .then_some(ultima)
}

pub fn estado_da_etapa(etapa: &EtapaDoCanal) -> &str {
    match etapa.coluna.as_str() {
        "backlog" => "No Backlog",
        "pronta" => "Na fila",
        "rodando" => "Em andamento",
        "falhou" if etapa.desfecho.as_deref() == Some("parada") => "Interrompida",
        "falhou" => "Falhou",
        "revisao" => "Em revisão",
        "concluida" => "Concluída",
        outra => outra,
    }
}

pub fn recusa_do_canal(erro: &ErroApi) -> String {
    let ErroApi::Servidor { status, codigo } = erro else { return mensagem_da_recusa(erro) };
    match codigo.as_str() {
        "nao_encontrado" if *status == 404 => "Canal indisponível. Confira se o servidor está atualizado e se o ambiente ainda existe.",
        "canal_desatualizado" => "O pedido mudou em outro aparelho. Atualize o canal e confira a última tarefa.",
        "delegacao_desatualizada" => "A sequência mudou. Confira os responsáveis antes de tentar de novo.",
        "lider_indisponivel" => "O líder não pôde sugerir uma equipe agora. Escolha os bots diretamente ou tente de novo.",
        "agenda_sem_destino" => "O Agendador só inicia o fluxo. Selecione-o primeiro e escolha o responsável pela entrega.",
        "funcao_ausente" => "Falta um especialista da sequência na equipe. Escolha os responsáveis manualmente.",
        "funcao_ambigua" => "Há mais de um bot nessa função. Escolha o responsável nas menções.",
        "delegacao_circular" => "A delegação repetiria um bot ou excederia o limite de etapas. Confira as profissões.",
        "memoria_indisponivel" => "O trecho privado mudou ou o destino não é o revisor final. Selecione de novo.",
        "canal_em_uso" => "Há trabalho em andamento. Espere terminar antes de alterar a equipe.",
        "fluxo_duplicado" => "Já existe um fluxo com esse nome. Escolha outro.",
        "limite_de_fluxos" => "Este canal já tem o máximo de fluxos salvos.",
        "limite_de_pedidos" => "Este canal atingiu o limite de pedidos ativos. Espere um terminar ou pare um fluxo.",
        "equipe_invalida" => "Confira os membros do canal e se o líder pode sugerir uma sequência.",
        "entrega_indisponivel" => "A entrega ainda não está disponível. Abra a tarefa para conferir.",
        "dados_invalidos" => "Confira os dados do pedido e a seleção de membros.",
        _ => return mensagem_da_recusa(erro),
    }
    .into()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn repetir_manualmente_a_mesma_delegacao_preserva_a_chave() {
        let mut campo = CompositorDoCanal::default();
        campo.mencionar("a").unwrap();
        campo.funcao_inicial = Some("revisao".into());
        let previa = campo.preparar("Revise a nota").unwrap();
        assert_eq!(previa.funcao_inicial.as_deref(), Some("revisao"));
        campo.mencionar("a").unwrap();
        campo.mencionar("a").unwrap();
        let manual = campo.preparar("Revise a nota").unwrap();
        assert_eq!(manual.funcao_inicial, None);
        assert_eq!(manual.chave, previa.chave);
    }

    #[test]
    fn as_mencoes_definem_a_ordem_e_a_chave_dura_ate_a_confirmacao() {
        let mut campo = CompositorDoCanal::default();
        assert!(campo.preparar("sem equipe").is_err());
        campo.mencionar("b").unwrap();
        campo.mencionar("a").unwrap();
        assert!(campo.preparar("   ").is_err());
        let envio = campo.preparar("Rever").unwrap();
        assert_eq!(envio.ordem, ["b", "a"]);
        assert_eq!(campo.preparar(" Rever ").unwrap(), envio);
        assert_ne!(campo.preparar("Rever depois").unwrap().chave, envio.chave);
        campo.mencionar("b").unwrap();
        campo.mencionar("b").unwrap();
        assert_eq!(campo.ordem, ["a", "b"]);
        for n in campo.ordem.len()..limites::ETAPAS_DO_CANAL {
            campo.mencionar(&n.to_string()).unwrap();
        }
        assert!(campo.mencionar("além").is_err());
    }

    #[test]
    fn retirar_o_lider_deixa_a_equipe_manual_e_a_ordem_invalida_nao_troca_a_escolha() {
        let mut equipe = ConfiguracaoDoCanal { membros: vec!["a".into(), "b".into()], lider_id: Some("a".into()) };
        alternar_membro(&mut equipe, "a").unwrap();
        assert_eq!(equipe.lider_id, None);
        let canal = Canal { membros: equipe.membros, lider_id: None, fluxos: vec![], pedidos: vec![] };
        let mut campo = CompositorDoCanal::default();
        campo.escolher(&canal, vec!["b".into()]).unwrap();
        assert!(campo.escolher(&canal, vec!["a".into()]).is_err());
        assert!(campo.escolher(&canal, vec!["b".into(), "b".into()]).is_err());
        assert_eq!(campo.ordem, ["b"]);
    }
}
