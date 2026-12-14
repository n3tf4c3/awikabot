//! A lista de bots que o app mostra.
//!
//! Os eventos do fluxo (bot salvo, turno que começa ou termina) e as respostas dos pedidos do
//! próprio app mudam a lista na hora. A busca da lista inteira pode chegar depois de uma dessas
//! mudanças e ser mais velha que ela. A regra é a da lista de pedidos de aprovação
//! (`aprovacoes.rs`): quem busca guarda a revisão antes do pedido; se ela subiu no meio, a lista
//! que chega só acrescenta o bot que o app não conhecia, não tira nem troca nada, e a busca é
//! refeita.

use crate::contrato::{Bot, ServicoGoogle};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListaDeBots {
    bots: Vec<Bot>,
    /// Sobe a cada mudança que não veio de uma busca da lista inteira.
    revisao: u64,
}

/// Só leitura: quem muda a lista passa pelos métodos, que sobem a revisão.
impl std::ops::Deref for ListaDeBots {
    type Target = [Bot];

    fn deref(&self) -> &[Bot] {
        &self.bots
    }
}

impl ListaDeBots {
    pub fn revisao(&self) -> u64 {
        self.revisao
    }

    /// Um bot salvo, por evento do fluxo ou pela resposta de um pedido do app.
    pub fn guardar(&mut self, bot: Bot) {
        match self.bots.iter_mut().find(|atual| atual.id == bot.id) {
            Some(atual) => *atual = bot,
            None => self.bots.push(bot),
        }
        self.revisao += 1;
    }

    /// O começo ou o fim de uma resposta. Sobe a revisão mesmo sem o bot na lista: uma lista que
    /// chegue depois diria o contrário do que o fluxo já disse.
    pub fn marcar_turno(&mut self, bot_id: &str, ativo: bool) {
        if let Some(bot) = self.bots.iter_mut().find(|bot| bot.id == bot_id) {
            bot.turno_ativo = ativo;
        }
        self.revisao += 1;
    }

    /// Atualiza os serviços Google ativos de um bot logo após salvar as permissões.
    pub fn definir_servicos_google(&mut self, bot_id: &str, servicos: Option<Vec<ServicoGoogle>>) {
        if let Some(bot) = self.bots.iter_mut().find(|bot| bot.id == bot_id) {
            bot.servicos_google = servicos;
        }
        self.revisao += 1;
    }

    /// A lista de `GET /v1/bots`. `revisao_no_pedido` é a revisão que o app tinha ao pedir a lista.
    /// Devolve `true` se a lista estava em dia e tomou o lugar da anterior; com `false`, ela só
    /// acrescentou os bots desconhecidos, e quem chamou busca de novo.
    pub fn aplicar_lista(&mut self, lista: Vec<Bot>, revisao_no_pedido: u64) -> bool {
        let em_dia = self.revisao == revisao_no_pedido;
        if em_dia {
            self.bots = lista;
        } else {
            for bot in lista {
                if !self.bots.iter().any(|atual| atual.id == bot.id) {
                    self.bots.push(bot);
                }
            }
        }
        em_dia
    }
}

#[cfg(test)]
mod testes {
    use super::*;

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

    fn nomes(lista: &ListaDeBots) -> Vec<&str> {
        lista.iter().map(|bot| bot.nome.as_str()).collect()
    }

    #[test]
    fn a_lista_em_dia_toma_o_lugar_da_anterior() {
        let mut lista = ListaDeBots::default();
        assert!(lista.aplicar_lista(vec![bot("a", "Scout"), bot("b", "Vigia")], lista.revisao()));
        assert_eq!(nomes(&lista), ["Scout", "Vigia"]);
        assert!(lista.aplicar_lista(vec![bot("b", "Vigia")], lista.revisao()));
        assert_eq!(nomes(&lista), ["Vigia"]);
    }

    #[test]
    fn a_lista_pedida_antes_de_um_bot_novo_nao_o_tira_da_tela() {
        let mut lista = ListaDeBots::default();
        lista.aplicar_lista(vec![bot("a", "Scout")], 0);
        let no_pedido = lista.revisao();
        lista.guardar(bot("b", "Novo"));
        assert!(!lista.aplicar_lista(vec![bot("a", "Scout")], no_pedido), "a lista velha pede outra busca");
        assert_eq!(nomes(&lista), ["Scout", "Novo"]);
    }

    #[test]
    fn a_lista_pedida_antes_de_uma_edicao_nao_a_desfaz() {
        let mut lista = ListaDeBots::default();
        lista.aplicar_lista(vec![bot("a", "Scout")], 0);
        let no_pedido = lista.revisao();
        lista.guardar(bot("a", "Scout editado"));
        assert!(!lista.aplicar_lista(vec![bot("a", "Scout")], no_pedido));
        assert_eq!(nomes(&lista), ["Scout editado"]);
    }

    #[test]
    fn a_lista_pedida_antes_do_fim_de_um_turno_nao_volta_a_marca_de_respondendo() {
        let mut lista = ListaDeBots::default();
        let mut respondendo = bot("a", "Scout");
        respondendo.turno_ativo = true;
        lista.aplicar_lista(vec![respondendo.clone()], 0);
        let no_pedido = lista.revisao();
        lista.marcar_turno("a", false);
        assert!(!lista.aplicar_lista(vec![respondendo], no_pedido));
        assert!(!lista[0].turno_ativo);
    }

    #[test]
    fn a_lista_velha_ainda_acrescenta_o_bot_que_o_app_nao_conhecia() {
        let mut lista = ListaDeBots::default();
        let no_pedido = lista.revisao();
        // O fluxo marcou um turno de um bot que a lista ainda não tinha.
        lista.marcar_turno("a", true);
        assert!(!lista.aplicar_lista(vec![bot("a", "Scout")], no_pedido));
        assert_eq!(nomes(&lista), ["Scout"]);
    }
}
