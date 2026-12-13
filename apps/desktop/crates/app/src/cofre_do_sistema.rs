//! A sessão no cofre de credenciais do sistema: Gerenciador de Credenciais no Windows, Chaves no
//! macOS. O token do computador nunca vai para um arquivo comum.

use awikabot_cliente::sessao::{Cofre, ErroDoCofre};

/// Nome do item dentro do serviço. Um computador guarda uma sessão só.
const ITEM: &str = "sessao";

// No Windows, operações em paralelo, mesmo em serviços distintos, causaram
// falhas intermitentes na autorização após a gravação. Protege só a chamada
// nativa, sem segurar a trava durante uma consulta de rede ou um cartão.
static ACESSO: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn acesso_exclusivo() -> Result<std::sync::MutexGuard<'static, ()>, ErroDoCofre> {
    ACESSO.lock().map_err(|_| ErroDoCofre("acesso ao cofre interrompido".into()))
}

pub struct CofreDoSistema {
    servico: String,
}

impl CofreDoSistema {
    /// O cofre do app. Em desenvolvimento o serviço tem outro nome, para um build de teste não
    /// mexer na sessão do app instalado. Ainda em desenvolvimento, `AWIKA_COFRE_DE_PROVA` troca
    /// o serviço por um só daquela execução: é o que a prova visual usa para não mexer na sessão
    /// de quem desenvolve. O build de release ignora a variável.
    pub fn do_app() -> Self {
        if !cfg!(debug_assertions) {
            return Self::com_servico("awikabot");
        }
        let de_prova = std::env::var("AWIKA_COFRE_DE_PROVA")
            .ok()
            .filter(|nome| !nome.is_empty() && nome.len() <= 40 && nome.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'));
        match de_prova {
            Some(nome) => Self::com_servico(&format!("awikabot (prova {nome})")),
            None => Self::com_servico("awikabot (desenvolvimento)"),
        }
    }

    pub fn com_servico(servico: &str) -> Self {
        Self { servico: servico.to_owned() }
    }

    fn item(&self) -> Result<keyring::Entry, ErroDoCofre> {
        keyring::Entry::new(&self.servico, ITEM).map_err(erro)
    }
}

/// A mensagem do sistema, sem o valor guardado: os erros do cofre não o carregam.
fn erro(erro: keyring::Error) -> ErroDoCofre {
    ErroDoCofre(erro.to_string())
}

impl Cofre for CofreDoSistema {
    fn ler(&self) -> Result<Option<String>, ErroDoCofre> {
        let _acesso = acesso_exclusivo()?;
        match self.item()?.get_password() {
            Ok(valor) => Ok(Some(valor)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(outro) => Err(erro(outro)),
        }
    }

    fn gravar(&self, valor: &str) -> Result<(), ErroDoCofre> {
        let _acesso = acesso_exclusivo()?;
        self.item()?.set_password(valor).map_err(erro)
    }

    fn apagar(&self) -> Result<(), ErroDoCofre> {
        let _acesso = acesso_exclusivo()?;
        match self.item()?.delete_credential() {
            // Apagar o que não existe já deixa o cofre como se queria.
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(outro) => Err(erro(outro)),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "o chaveiro pode pedir senha na CI")]
    fn cofre_expo_reabre_no_sistema_e_sai_com_o_pareamento() {
        use awikabot_cliente::{
            expo::{Cartao, Estado, Permissao},
            sessao,
        };
        struct Limpeza(CofreDoSistema);
        impl Drop for Limpeza {
            fn drop(&mut self) {
                let _ = self.0.apagar();
            }
        }
        let nome = format!(
            "awikabot-expo-teste-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let cofre = CofreDoSistema::com_servico(&nome);
        assert!(cofre.ler().unwrap().is_none());
        let limpeza = Limpeza(cofre);
        let cofre = &limpeza.0;
        let sessao = sessao::Sessao {
            servidor: "https://exemplo.com".into(),
            token: "aparelho".into(),
            dispositivo: awikabot_cliente::contrato::Dispositivo { id: "abcdefgh12345678".into(), nome: "Teste".into(), criado_em: 1 },
        };
        sessao::guardar(cofre, &sessao).unwrap();
        let bot = "abcdefgh12345678";
        let mut painel = Cartao::abrir(cofre, &sessao.credencial(), bot).unwrap();
        painel.conectar(cofre, "12345678-aaaa-cccc-bbbb-123456789abc", "marcador-ficticio").unwrap();
        let op = painel.autorizar(cofre, bot, Permissao::AteRevogar).unwrap();
        assert_eq!(op.executar_simulada(cofre), Ok(Estado::Concluida));
        drop(painel);
        let novo = CofreDoSistema::com_servico(&nome);
        assert!(Cartao::abrir(&novo, &sessao.credencial(), bot).unwrap().recorrente());
        assert_eq!(sessao::carregar(&novo), Some(sessao));
        sessao::esquecer(&novo).unwrap();
        assert!(cofre.ler().unwrap().is_none());
    }

    /// Grava, lê e apaga um item de teste no cofre de verdade deste computador, num serviço com o
    /// número do processo no nome. O item é apagado no fim, passe ou falhe.
    #[test]
    #[cfg_attr(target_os = "macos", ignore = "na CI do macOS o chaveiro pode pedir senha; conferir num Mac")]
    fn grava_le_e_apaga_no_cofre_de_verdade() {
        struct Limpeza<'a>(&'a CofreDoSistema);
        impl Drop for Limpeza<'_> {
            fn drop(&mut self) {
                let _ = self.0.apagar();
            }
        }

        let cofre = CofreDoSistema::com_servico(&format!("awikabot-teste-{}", std::process::id()));
        let _limpeza = Limpeza(&cofre);

        assert_eq!(cofre.ler(), Ok(None), "o serviço de teste começa vazio");
        assert_eq!(cofre.apagar(), Ok(()), "apagar o que não existe não é erro");

        let valor = r#"{"servidor":"https://bots.exemplo.com","token":"valor de teste, com acentuação"}"#;
        assert_eq!(cofre.gravar(valor), Ok(()));
        assert_eq!(cofre.ler().as_ref().map(|lido| lido.as_deref()), Ok(Some(valor)));

        assert_eq!(cofre.gravar("outro"), Ok(()));
        assert_eq!(cofre.ler().as_ref().map(|lido| lido.as_deref()), Ok(Some("outro")));

        assert_eq!(cofre.apagar(), Ok(()));
        assert_eq!(cofre.ler(), Ok(None));
    }
}
