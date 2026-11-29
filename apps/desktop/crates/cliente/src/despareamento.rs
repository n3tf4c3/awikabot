//! O "Desparear" pedido pela pessoa: a limpeza do cofre e a revogação no servidor, cada uma com o
//! próprio desfecho.
//!
//! O cofre é esvaziado na hora, antes de qualquer outra coisa, e o servidor é avisado depois. Se
//! uma das duas não dá certo, o acesso deste computador pode continuar valendo: com o cofre
//! intacto, a próxima abertura volta à sessão; com a revogação sem resposta, o token segue aceito
//! no servidor. A tela de pareamento diz isso e oferece tentar de novo o que falhou.

use crate::api::{Credencial, ErroApi};
use crate::sessao::{self, Cofre};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revogacao {
    /// O pedido ao servidor ainda não voltou.
    EmAndamento,
    /// O servidor não aceita mais o token: revogou agora, ou já o recusava.
    Confirmada,
    /// Sem confirmação: servidor fora do ar, sem rede, resposta de um proxy ou erro do servidor.
    SemConfirmacao,
}

impl Revogacao {
    pub fn da_resposta(resposta: &Result<(), ErroApi>) -> Self {
        match resposta {
            // A recusa do token é a própria confirmação: ele já não vale lá.
            Ok(()) | Err(ErroApi::NaoAutenticado) => Self::Confirmada,
            Err(_) => Self::SemConfirmacao,
        }
    }
}

/// Um despareamento que ainda não terminou, ou que terminou com alguma parte por fazer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Despareamento {
    /// A credencial que saiu de uso. Fica só na memória, para revogar de novo se a pessoa pedir.
    credencial: Credencial,
    cofre_limpo: bool,
    revogacao: Revogacao,
    /// Cada pedido de revogação leva o número da tentativa: a resposta de uma tentativa anterior
    /// não muda o que se sabe da atual.
    tentativa: u32,
}

const NO_SERVIDOR: &str = "Tente de novo ou peça a quem administra o servidor que revogue este computador.";

impl Despareamento {
    /// Esvazia o cofre e devolve o despareamento à espera da revogação, com o número da tentativa
    /// que o pedido ao servidor tem de levar.
    pub fn comecar(credencial: Credencial, cofre: &dyn Cofre) -> (Self, u32) {
        let cofre_limpo = sessao::esquecer(cofre).is_ok();
        (Self { credencial, cofre_limpo, revogacao: Revogacao::EmAndamento, tentativa: 0 }, 0)
    }

    pub fn credencial(&self) -> &Credencial {
        &self.credencial
    }

    pub fn cofre_limpo(&self) -> bool {
        self.cofre_limpo
    }

    pub fn revogacao(&self) -> Revogacao {
        self.revogacao
    }

    /// Registra a resposta do servidor. A de uma tentativa que não é a atual é ignorada.
    pub fn ao_revogar(&mut self, tentativa: u32, resposta: &Result<(), ErroApi>) {
        if tentativa == self.tentativa && self.revogacao == Revogacao::EmAndamento {
            self.revogacao = Revogacao::da_resposta(resposta);
        }
    }

    /// Terminou com tudo feito: o cofre vazio e o servidor recusando o token.
    pub fn concluido(&self) -> bool {
        self.cofre_limpo && self.revogacao == Revogacao::Confirmada
    }

    /// Há o que repetir: o cofre que não se esvaziou ou a revogação que não foi confirmada.
    pub fn pode_tentar_de_novo(&self) -> bool {
        !self.cofre_limpo || self.revogacao == Revogacao::SemConfirmacao
    }

    /// Repete só o que falhou. Devolve o número da tentativa quando a revogação tem de ser pedida
    /// de novo ao servidor.
    pub fn tentar_de_novo(&mut self, cofre: &dyn Cofre) -> Option<u32> {
        if !self.cofre_limpo {
            self.cofre_limpo = sessao::esquecer(cofre).is_ok();
        }
        (self.revogacao == Revogacao::SemConfirmacao).then(|| {
            self.tentativa += 1;
            self.revogacao = Revogacao::EmAndamento;
            self.tentativa
        })
    }

    /// O que a tela de pareamento diz. Nada quando tudo deu certo, nem enquanto o primeiro pedido
    /// ao servidor não voltou e o cofre já está vazio: no caso comum a resposta vem logo.
    pub fn aviso(&self) -> Option<String> {
        match (self.cofre_limpo, self.revogacao) {
            (true, Revogacao::Confirmada) => None,
            (true, Revogacao::EmAndamento) => (self.tentativa > 0).then(|| "Avisando o servidor…".to_owned()),
            (true, Revogacao::SemConfirmacao) => {
                Some(format!("O servidor não confirmou a saída deste computador, e o acesso dele pode continuar valendo lá. {NO_SERVIDOR}"))
            }
            (false, Revogacao::EmAndamento) => {
                Some("Não foi possível apagar o pareamento do cofre do sistema. Avisando o servidor…".to_owned())
            }
            (false, Revogacao::Confirmada) => Some(
                "O servidor não aceita mais este computador, mas o pareamento ficou no cofre do sistema. Tente de novo para apagá-lo."
                    .to_owned(),
            ),
            (false, Revogacao::SemConfirmacao) => Some(format!(
                "Este computador continua com acesso ao servidor: não foi possível apagar o pareamento do cofre do sistema nem avisar o servidor. {NO_SERVIDOR}"
            )),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::contrato::Dispositivo;
    use crate::sessao::{CofreEmMemoria, Sessao};

    fn guardada() -> Sessao {
        Sessao {
            servidor: "https://bots.exemplo.com".into(),
            token: "t".repeat(43),
            dispositivo: Dispositivo { id: "abcdefgh12345678".into(), nome: "Computador de teste".into(), criado_em: 1 },
        }
    }

    fn cofre_com_a_sessao() -> CofreEmMemoria {
        CofreEmMemoria::com(&sessao::serializar(&guardada()))
    }

    fn fora_do_ar() -> Result<(), ErroApi> {
        Err(ErroApi::Rede("conexão recusada".into()))
    }

    #[test]
    fn a_revogacao_so_e_confirmada_quando_o_servidor_responde_ou_ja_recusa_o_token() {
        assert_eq!(Revogacao::da_resposta(&Ok(())), Revogacao::Confirmada);
        assert_eq!(Revogacao::da_resposta(&Err(ErroApi::NaoAutenticado)), Revogacao::Confirmada);
        for erro in [
            ErroApi::Rede("sem rede".into()),
            ErroApi::NoCaminho { status: 401 },
            ErroApi::NoCaminho { status: 502 },
            ErroApi::Servidor { status: 500, codigo: "erro_interno".into() },
            ErroApi::RespostaInvalida,
        ] {
            assert_eq!(Revogacao::da_resposta(&Err(erro.clone())), Revogacao::SemConfirmacao, "{erro:?}");
        }
    }

    #[test]
    fn com_o_cofre_vazio_e_o_servidor_confirmando_nao_ha_aviso() {
        let cofre = cofre_com_a_sessao();
        let (mut despareamento, tentativa) = Despareamento::comecar(guardada().credencial(), &cofre);
        assert_eq!(cofre.valor(), None, "o cofre é esvaziado logo no começo");
        assert_eq!(despareamento.aviso(), None, "enquanto o servidor não responde, não há o que dizer");
        despareamento.ao_revogar(tentativa, &Ok(()));
        assert!(despareamento.concluido());
        assert_eq!(despareamento.aviso(), None);
        assert!(!despareamento.pode_tentar_de_novo());
    }

    #[test]
    fn servidor_fora_do_ar_avisa_que_o_acesso_pode_continuar_valendo() {
        let cofre = cofre_com_a_sessao();
        let (mut despareamento, tentativa) = Despareamento::comecar(guardada().credencial(), &cofre);
        despareamento.ao_revogar(tentativa, &fora_do_ar());
        assert!(!despareamento.concluido());
        assert!(despareamento.pode_tentar_de_novo());
        let aviso = despareamento.aviso().expect("aviso");
        assert!(aviso.contains("pode continuar valendo"), "{aviso}");
    }

    #[test]
    fn cofre_que_so_le_e_servidor_fora_do_ar_dizem_que_o_computador_continua_com_acesso() {
        let cofre = cofre_com_a_sessao();
        cofre.falhar_ao_apagar(true);
        cofre.falhar_ao_gravar(true);
        let (mut despareamento, tentativa) = Despareamento::comecar(guardada().credencial(), &cofre);
        assert!(!despareamento.cofre_limpo());
        assert!(despareamento.aviso().is_some_and(|aviso| aviso.contains("cofre do sistema")), "a falha do cofre aparece já");
        despareamento.ao_revogar(tentativa, &fora_do_ar());
        let aviso = despareamento.aviso().expect("aviso");
        assert!(aviso.starts_with("Este computador continua com acesso ao servidor"), "{aviso}");
        // É o que a próxima abertura encontraria: a sessão inteira no cofre.
        assert_eq!(sessao::carregar(&cofre), Some(guardada()));
    }

    #[test]
    fn o_servidor_que_ja_recusa_o_token_conta_como_revogado_mas_o_cofre_cheio_continua_no_aviso() {
        let cofre = cofre_com_a_sessao();
        cofre.falhar_ao_apagar(true);
        cofre.falhar_ao_gravar(true);
        let (mut despareamento, tentativa) = Despareamento::comecar(guardada().credencial(), &cofre);
        despareamento.ao_revogar(tentativa, &Err(ErroApi::NaoAutenticado));
        assert_eq!(despareamento.revogacao(), Revogacao::Confirmada);
        assert!(despareamento.aviso().is_some_and(|aviso| aviso.contains("ficou no cofre")));
        assert!(despareamento.pode_tentar_de_novo());
        // Tentar de novo só mexe no cofre: o servidor já confirmou.
        cofre.falhar_ao_apagar(false);
        assert_eq!(despareamento.tentar_de_novo(&cofre), None);
        assert!(despareamento.concluido());
        assert_eq!(cofre.valor(), None);
    }

    #[test]
    fn tentar_de_novo_repete_o_que_falhou_e_ignora_a_resposta_atrasada_da_tentativa_anterior() {
        let cofre = cofre_com_a_sessao();
        cofre.falhar_ao_apagar(true);
        cofre.falhar_ao_gravar(true);
        let (mut despareamento, primeira) = Despareamento::comecar(guardada().credencial(), &cofre);
        despareamento.ao_revogar(primeira, &fora_do_ar());

        cofre.falhar_ao_gravar(false);
        let segunda = despareamento.tentar_de_novo(&cofre).expect("a revogação é pedida de novo");
        assert_ne!(segunda, primeira);
        assert!(despareamento.cofre_limpo(), "sem apagar, grava um valor que não é sessão");
        assert_eq!(sessao::carregar(&cofre), None);
        assert_eq!(despareamento.revogacao(), Revogacao::EmAndamento);
        assert_eq!(despareamento.aviso().as_deref(), Some("Avisando o servidor…"), "quem pediu de novo vê que está andando");

        // Uma resposta da primeira tentativa que chega agora não vale pela segunda.
        despareamento.ao_revogar(primeira, &Ok(()));
        assert_eq!(despareamento.revogacao(), Revogacao::EmAndamento);
        despareamento.ao_revogar(segunda, &Ok(()));
        assert!(despareamento.concluido());
        assert_eq!(despareamento.aviso(), None);
    }

    #[test]
    fn a_credencial_guardada_para_tentar_de_novo_nao_mostra_o_token() {
        let cofre = cofre_com_a_sessao();
        let (despareamento, _) = Despareamento::comecar(guardada().credencial(), &cofre);
        assert_eq!(despareamento.credencial(), &guardada().credencial());
        assert!(!format!("{despareamento:?}").contains(&guardada().token));
    }
}
