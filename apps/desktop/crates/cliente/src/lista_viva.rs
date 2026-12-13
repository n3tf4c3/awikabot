//! Uma lista que o fluxo de eventos, as respostas dos pedidos do app e a busca da lista inteira
//! mudam, cada um chegando quando chega. É a regra de `lista_de_bots.rs`, com uma revisão a mais,
//! por item, e a lembrança do que foi tirado:
//!
//! - o que vem do fluxo sempre entra;
//! - a resposta de um pedido do app sobre um item só entra se ninguém mexeu nesse item desde que
//!   o pedido saiu: quem pede guarda `revisao_de(id)` antes, e um evento que tenha chegado no meio
//!   é igual à resposta ou mais novo que ela;
//! - a lista inteira só toma o lugar da anterior se nada mudou desde que foi pedida. Se mudou, ela
//!   só acrescenta o item desconhecido, não tira nem troca nada, e a busca é refeita;
//! - o item tirado não volta por uma lista atrasada nem por uma resposta atrasada.
//!
//! Os ambientes, as tarefas, os templates e as rotinas do quadro são quatro destas (`quadro.rs`).

use std::collections::{HashMap, HashSet};

use crate::contrato::{Ambiente, Rotina, Tarefa, Template};

/// O que tem um id do servidor.
pub trait ComId {
    fn id(&self) -> &str;
}

impl ComId for Ambiente {
    fn id(&self) -> &str {
        &self.id
    }
}

impl ComId for Tarefa {
    fn id(&self) -> &str {
        &self.id
    }
}

impl ComId for Template {
    fn id(&self) -> &str {
        &self.id
    }
}

impl ComId for Rotina {
    fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListaViva<T> {
    /// Na ordem em que chegaram: a da lista do servidor, e o que veio depois no fim.
    itens: Vec<T>,
    /// Sobe a cada mudança que não veio de uma busca da lista inteira.
    revisao: u64,
    /// A última mudança de cada item, pela mesma conta. O id que nunca mudou não está aqui e vale 0.
    revisao_do_item: HashMap<String, u64>,
    /// O que foi tirado. Fica até o fim da sessão: são poucos ids, e uma lista pedida antes de
    /// qualquer um deles sair ainda pode chegar.
    tirados: HashSet<String>,
}

// Escrito à mão: o `derive` pediria `T: Default`, que os tipos do contrato não têm.
impl<T> Default for ListaViva<T> {
    fn default() -> Self {
        Self { itens: Vec::new(), revisao: 0, revisao_do_item: HashMap::new(), tirados: HashSet::new() }
    }
}

impl<T: ComId> ListaViva<T> {
    pub fn itens(&self) -> &[T] {
        &self.itens
    }

    pub fn obter(&self, id: &str) -> Option<&T> {
        self.itens.iter().find(|item| item.id() == id)
    }

    /// Distingue uma exclusão confirmada de um item que a lista ainda não recebeu.
    pub(crate) fn foi_tirado(&self, id: &str) -> bool {
        self.tirados.contains(id)
    }

    /// Uma única mudança do servidor pode afetar vários itens. O ajuste preserva o id
    /// e devolve true só para os itens alterados, invalidando apenas as respostas deles.
    pub(crate) fn ajustar(&mut self, mut ajustar: impl FnMut(&mut T) -> bool) {
        for item in &mut self.itens {
            if ajustar(item) {
                self.revisao += 1;
                self.revisao_do_item.insert(item.id().to_owned(), self.revisao);
            }
        }
    }

    /// A foto lê as tarefas antes dos cadastros. Uma lista completa e em dia também
    /// confirma exclusões perdidas na desconexão, inclusive de itens só vistos por referência.
    pub(crate) fn lembrar_ausencias<'a>(&'a mut self, lista: &[T], referencias: impl Iterator<Item = &'a str>) {
        let presentes: HashSet<_> = lista.iter().map(ComId::id).collect();
        let conhecidos = self.itens.iter().map(ComId::id).chain(referencias);
        self.tirados.extend(conhecidos.filter(|id| !presentes.contains(id)).map(str::to_owned));
    }

    /// Sobe a cada `guardar`, a cada `guardar_da_resposta` aceito, ajuste e `tirar`.
    pub fn revisao(&self) -> u64 {
        self.revisao
    }

    /// A revisão que o app guarda antes de um pedido sobre este item; 0 para o id que nunca mudou
    /// por evento nem por resposta, e é esse o valor de quem vai criar um item.
    pub fn revisao_de(&self, id: &str) -> u64 {
        self.revisao_do_item.get(id).copied().unwrap_or(0)
    }

    fn por(&mut self, item: T) {
        self.revisao += 1;
        self.revisao_do_item.insert(item.id().to_owned(), self.revisao);
        match self.itens.iter_mut().find(|atual| atual.id() == item.id()) {
            Some(atual) => *atual = item,
            None => self.itens.push(item),
        }
    }

    /// Um item salvo que chegou pelo fluxo: troca o que havia, no lugar, ou entra no fim. O fluxo
    /// vem em ordem; o que ele traz vale, mesmo de um id que tinha sido tirado.
    pub fn guardar(&mut self, item: T) {
        self.tirados.remove(item.id());
        self.por(item);
    }

    /// O item que o servidor devolveu a um pedido do app. `revisao_no_pedido` é o `revisao_de` do
    /// id tirado antes de o pedido sair. Com `false`, a resposta foi descartada: o item mudou ou
    /// saiu no meio, e o que o app tem é igual a ela ou mais novo.
    pub fn guardar_da_resposta(&mut self, item: T, revisao_no_pedido: u64) -> bool {
        if self.tirados.contains(item.id()) || self.revisao_de(item.id()) != revisao_no_pedido {
            return false;
        }
        self.por(item);
        true
    }

    /// O item saiu: apagado no servidor, ou fora do que esta lista mostra. O id fica lembrado, e
    /// a revisão sobe mesmo sem o item na lista: uma lista que chegue depois diria o contrário.
    pub fn tirar(&mut self, id: &str) {
        self.itens.retain(|item| item.id() != id);
        self.revisao += 1;
        self.revisao_do_item.insert(id.to_owned(), self.revisao);
        self.tirados.insert(id.to_owned());
    }

    /// A lista inteira, do servidor. `revisao_no_pedido` é a revisão que o app tinha ao pedi-la.
    /// Devolve `true` se a lista estava em dia e tomou o lugar da anterior; com `false`, ela só
    /// acrescentou os itens desconhecidos, e quem chamou busca de novo.
    pub fn aplicar_lista(&mut self, lista: Vec<T>, revisao_no_pedido: u64) -> bool {
        let em_dia = self.revisao == revisao_no_pedido;
        self.por_lista(lista, em_dia);
        em_dia
    }

    /// O miolo de `aplicar_lista`, para quem decide por outra conta se a lista está em dia: o
    /// quadro soma as revisões das listas dele. A lista não sobe revisão nenhuma.
    pub(crate) fn por_lista(&mut self, lista: Vec<T>, em_dia: bool) {
        if em_dia {
            // O servidor disse, depois de tudo o que o app sabe, que estes itens existem.
            for item in &lista {
                self.tirados.remove(item.id());
            }
            self.itens = lista;
            return;
        }
        for item in lista {
            if !self.tirados.contains(item.id()) && self.obter(item.id()).is_none() {
                self.itens.push(item);
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn ambiente(id: &str, nome: &str) -> Ambiente {
        Ambiente { id: id.into(), nome: nome.into(), criado_em: 1, atualizado_em: 1 }
    }

    fn nomes(lista: &ListaViva<Ambiente>) -> Vec<&str> {
        lista.itens().iter().map(|ambiente| ambiente.nome.as_str()).collect()
    }

    fn com(ambientes: &[(&str, &str)]) -> ListaViva<Ambiente> {
        let mut lista = ListaViva::default();
        assert!(lista.aplicar_lista(ambientes.iter().map(|(id, nome)| ambiente(id, nome)).collect(), 0));
        lista
    }

    // --- A lista inteira --------------------------------------------------------------------

    #[test]
    fn a_lista_em_dia_toma_o_lugar_da_anterior_sem_subir_a_revisao() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        assert_eq!(nomes(&lista), ["Site", "Loja"]);
        assert!(lista.aplicar_lista(vec![ambiente("b", "Loja nova")], lista.revisao()));
        assert_eq!(nomes(&lista), ["Loja nova"]);
        assert_eq!(lista.revisao(), 0);
        assert_eq!(lista.obter("b").map(|ambiente| ambiente.nome.as_str()), Some("Loja nova"));
        assert_eq!(lista.obter("a"), None);
    }

    #[test]
    fn a_lista_pedida_antes_de_um_evento_nao_tira_nem_troca_nada_e_so_acrescenta() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        let no_pedido = lista.revisao();
        lista.guardar(ambiente("a", "Site editado"));
        lista.guardar(ambiente("c", "Novo"));
        // A lista foi montada antes dos dois eventos: sem o "c", com o "a" antigo, e com um "d"
        // que o app não conhecia.
        assert!(!lista.aplicar_lista(vec![ambiente("a", "Site"), ambiente("d", "Outro")], no_pedido), "a lista velha pede outra busca");
        assert_eq!(nomes(&lista), ["Site editado", "Loja", "Novo", "Outro"]);
    }

    #[test]
    fn a_busca_seguinte_em_dia_faz_a_limpeza() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        let no_pedido = lista.revisao();
        lista.guardar(ambiente("c", "Novo"));
        assert!(!lista.aplicar_lista(vec![ambiente("a", "Site")], no_pedido));
        assert!(lista.aplicar_lista(vec![ambiente("a", "Site"), ambiente("c", "Novo")], lista.revisao()));
        assert_eq!(nomes(&lista), ["Site", "Novo"]);
    }

    // --- O fluxo ----------------------------------------------------------------------------

    #[test]
    fn o_que_vem_do_fluxo_troca_no_lugar_ou_entra_no_fim_e_sobe_as_duas_revisoes() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        assert_eq!((lista.revisao(), lista.revisao_de("a"), lista.revisao_de("zz")), (0, 0, 0));
        lista.guardar(ambiente("a", "Site editado"));
        lista.guardar(ambiente("c", "Novo"));
        assert_eq!(nomes(&lista), ["Site editado", "Loja", "Novo"]);
        assert_eq!(lista.revisao(), 2);
        // A revisão de um item só muda quando mexem nele.
        assert_eq!((lista.revisao_de("a"), lista.revisao_de("b"), lista.revisao_de("c")), (1, 0, 2));
    }

    // --- A resposta de um pedido do app -----------------------------------------------------

    #[test]
    fn a_resposta_entra_se_ninguem_mexeu_no_item_desde_o_pedido() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        let no_pedido = lista.revisao_de("a");
        // Um evento de outro item, no meio, não atrapalha.
        lista.guardar(ambiente("b", "Loja editada"));
        assert!(lista.guardar_da_resposta(ambiente("a", "Site renomeado"), no_pedido));
        assert_eq!(nomes(&lista), ["Site renomeado", "Loja editada"]);
        assert_eq!(lista.revisao(), 2, "a resposta aceita sobe a revisão: uma lista pedida antes dela é velha");
    }

    #[test]
    fn a_resposta_e_descartada_se_um_evento_ja_mexeu_no_item() {
        let mut lista = com(&[("a", "Site")]);
        let no_pedido = lista.revisao_de("a");
        lista.guardar(ambiente("a", "Renomeado em outro aparelho"));
        let antes = lista.clone();
        assert!(!lista.guardar_da_resposta(ambiente("a", "Site renomeado"), no_pedido));
        assert_eq!(lista, antes, "a resposta descartada não muda nada, nem a revisão");
    }

    #[test]
    fn a_resposta_de_uma_criacao_usa_a_revisao_zero() {
        let mut lista: ListaViva<Ambiente> = ListaViva::default();
        assert!(lista.guardar_da_resposta(ambiente("a", "Site"), lista.revisao_de("a")));
        assert_eq!(nomes(&lista), ["Site"]);

        // O evento da própria criação chegou antes da resposta: ela não entra de novo.
        let mut lista: ListaViva<Ambiente> = ListaViva::default();
        lista.guardar(ambiente("a", "Site"));
        lista.guardar(ambiente("a", "Site já renomeado"));
        assert!(!lista.guardar_da_resposta(ambiente("a", "Site"), 0));
        assert_eq!(nomes(&lista), ["Site já renomeado"]);
    }

    #[test]
    fn duas_respostas_com_a_mesma_revisao_guardada_so_a_primeira_entra() {
        let mut lista = com(&[("a", "Site")]);
        let no_pedido = lista.revisao_de("a");
        assert!(lista.guardar_da_resposta(ambiente("a", "Primeira"), no_pedido));
        assert!(!lista.guardar_da_resposta(ambiente("a", "Segunda"), no_pedido));
        assert_eq!(nomes(&lista), ["Primeira"]);
    }

    // --- O item tirado ----------------------------------------------------------------------

    #[test]
    fn o_item_tirado_sai_e_nao_volta_por_lista_atrasada_nem_por_resposta_atrasada() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        let (lista_no_pedido, item_no_pedido) = (lista.revisao(), lista.revisao_de("a"));
        lista.tirar("a");
        assert_eq!(nomes(&lista), ["Loja"]);
        assert_eq!((lista.revisao(), lista.revisao_de("a"), lista.revisao_de("b")), (1, 1, 0), "sair também é uma mudança do item");
        assert!(!lista.aplicar_lista(vec![ambiente("a", "Site"), ambiente("b", "Loja")], lista_no_pedido));
        assert_eq!(nomes(&lista), ["Loja"]);
        assert!(!lista.guardar_da_resposta(ambiente("a", "Site renomeado"), item_no_pedido));
        // Nem com a revisão de agora: o id tirado não volta por resposta.
        assert!(!lista.guardar_da_resposta(ambiente("a", "Site renomeado"), lista.revisao_de("a")));
        assert_eq!(nomes(&lista), ["Loja"]);
    }

    #[test]
    fn tirar_um_id_desconhecido_tambem_sobe_a_revisao_e_o_lembra() {
        let mut lista: ListaViva<Ambiente> = ListaViva::default();
        let no_pedido = lista.revisao();
        // O evento de apagar chegou antes da lista que ainda trazia o item.
        lista.tirar("a");
        assert!(!lista.aplicar_lista(vec![ambiente("a", "Site"), ambiente("b", "Loja")], no_pedido));
        assert_eq!(nomes(&lista), ["Loja"]);
    }

    #[test]
    fn o_tirado_continua_fora_depois_de_uma_lista_em_dia_que_nao_o_traz() {
        let mut lista = com(&[("a", "Site"), ("b", "Loja")]);
        let da_primeira_busca = lista.revisao();
        lista.tirar("a");
        // Uma busca nova chega em dia; a primeira, pedida antes de o item sair, chega depois dela.
        assert!(lista.aplicar_lista(vec![ambiente("b", "Loja")], lista.revisao()));
        assert!(!lista.aplicar_lista(vec![ambiente("a", "Site"), ambiente("b", "Loja")], da_primeira_busca));
        assert_eq!(nomes(&lista), ["Loja"]);
    }

    #[test]
    fn so_o_fluxo_e_a_lista_em_dia_trazem_de_volta_um_id_tirado() {
        let mut lista = com(&[("a", "Site")]);
        lista.tirar("a");
        lista.guardar(ambiente("a", "De volta pelo fluxo"));
        assert_eq!(nomes(&lista), ["De volta pelo fluxo"]);
        assert!(lista.guardar_da_resposta(ambiente("a", "E já aceita resposta"), lista.revisao_de("a")));

        let mut lista = com(&[("a", "Site")]);
        let antes_de_sair = lista.revisao_de("a");
        lista.tirar("a");
        assert!(lista.aplicar_lista(vec![ambiente("a", "De volta pela lista em dia")], lista.revisao()));
        // A resposta de um pedido de antes de o item sair continua velha depois de ele voltar.
        assert!(!lista.guardar_da_resposta(ambiente("a", "Resposta de antes de sair"), antes_de_sair));
        assert_eq!(nomes(&lista), ["De volta pela lista em dia"]);
        assert!(lista.guardar_da_resposta(ambiente("a", "E já aceita resposta"), lista.revisao_de("a")));
        assert_eq!(nomes(&lista), ["E já aceita resposta"]);
    }
}
