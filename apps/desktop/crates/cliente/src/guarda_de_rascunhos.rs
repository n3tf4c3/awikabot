//! Os rascunhos que sobrevivem ao app fechado: num arquivo da pasta de dados, cifrado por quem
//! sabe guardar segredo no sistema. No Windows, é a proteção de dados da conta da pessoa: só ela,
//! nesse computador, decifra o arquivo. Regra sem tela, com teste; a cifra de verdade fica no app.
//!
//! - O arquivo é de uma sessão: do servidor e do aparelho pareado. O de outra sessão não é lido,
//!   e a primeira gravação da sessão atual o substitui.
//! - Desparear, ou o servidor recusar o token, apaga o arquivo.
//! - Arquivo que não se decifra ou fora do formato não vira rascunho, e o de um bot com id
//!   estranho ou com texto acima do limite do contrato fica de fora.
//! - Sem nenhum rascunho, não há arquivo.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::api::id_valido;
use crate::contrato::limites;

/// Quem cifra e decifra o arquivo. `None` é falha: o texto não vai ao disco, e o que não se
/// decifra não é lido.
pub trait Cifra {
    fn cifrar(&self, claro: &[u8]) -> Option<Vec<u8>>;
    fn decifrar(&self, cifrado: &[u8]) -> Option<Vec<u8>>;
}

/// A sessão a que os rascunhos pertencem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dona {
    pub servidor: String,
    pub dispositivo: String,
}

#[derive(Serialize, Deserialize)]
struct Conteudo {
    versao: u32,
    servidor: String,
    dispositivo: String,
    rascunhos: BTreeMap<String, String>,
}

const VERSAO: u32 = 1;
/// Muito acima do que cabe: um rascunho por bot, cada um no limite do contrato.
const TETO_DO_ARQUIVO: u64 = 16 * 1024 * 1024;

pub struct GuardaDeRascunhos {
    arquivo: PathBuf,
    cifra: Arc<dyn Cifra>,
}

impl GuardaDeRascunhos {
    pub fn new(arquivo: PathBuf, cifra: Arc<dyn Cifra>) -> Self {
        Self { arquivo, cifra }
    }

    /// Os rascunhos guardados pela sessão `dona`, por bot. Sem arquivo, com o de outra sessão ou
    /// com um que não se lê, nenhum.
    pub fn carregar(&self, dona: &Dona) -> BTreeMap<String, String> {
        self.ler().filter(|conteudo| conteudo.servidor == dona.servidor && conteudo.dispositivo == dona.dispositivo).map_or_else(
            BTreeMap::new,
            |conteudo| {
                conteudo
                    .rascunhos
                    .into_iter()
                    .filter(|(bot_id, texto)| id_valido(bot_id) && !texto.is_empty() && texto.chars().count() <= limites::TEXTO)
                    .collect()
            },
        )
    }

    fn ler(&self) -> Option<Conteudo> {
        let mut cifrado = Vec::new();
        fs::File::open(&self.arquivo).ok()?.take(TETO_DO_ARQUIVO + 1).read_to_end(&mut cifrado).ok()?;
        if cifrado.len() as u64 > TETO_DO_ARQUIVO {
            return None;
        }
        let claro = self.cifra.decifrar(&cifrado)?;
        serde_json::from_slice::<Conteudo>(&claro).ok().filter(|conteudo| conteudo.versao == VERSAO)
    }

    /// Grava os rascunhos da sessão `dona` no lugar dos que havia, de qualquer sessão. Os vazios
    /// ficam de fora; sem nenhum, o arquivo é apagado. Escreve num arquivo ao lado e troca de
    /// nome no fim, para uma queda no meio não deixar o arquivo pela metade.
    pub fn gravar<'a>(&self, dona: &Dona, rascunhos: impl IntoIterator<Item = (&'a str, &'a str)>) -> io::Result<()> {
        let rascunhos: BTreeMap<String, String> = rascunhos
            .into_iter()
            .filter(|(_, texto)| !texto.is_empty())
            .map(|(bot_id, texto)| (bot_id.to_owned(), texto.to_owned()))
            .collect();
        if rascunhos.is_empty() {
            return self.apagar();
        }
        let conteudo = Conteudo { versao: VERSAO, servidor: dona.servidor.clone(), dispositivo: dona.dispositivo.clone(), rascunhos };
        let claro = serde_json::to_vec(&conteudo).map_err(io::Error::other)?;
        let cifrado = self.cifra.cifrar(&claro).ok_or_else(|| io::Error::other("a cifra recusou os rascunhos"))?;
        if let Some(pasta) = self.arquivo.parent() {
            fs::create_dir_all(pasta)?;
        }
        let provisorio = self.arquivo.with_extension("novo");
        fs::write(&provisorio, cifrado)?;
        fs::rename(&provisorio, &self.arquivo)
    }

    /// Apaga os rascunhos guardados, de qualquer sessão. Sem arquivo, não há o que apagar.
    pub fn apagar(&self) -> io::Result<()> {
        match fs::remove_file(&self.arquivo) {
            Err(erro) if erro.kind() != io::ErrorKind::NotFound => Err(erro),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod testes {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    const BOT_A: &str = "bot0000000000001";
    const BOT_B: &str = "bot0000000000002";

    /// Uma cifra de mentira, que só embaralha os bytes: o teste confere que o arquivo não leva o
    /// texto às claras e que o que não se decifra não é lido.
    #[derive(Default)]
    struct Embaralha {
        recusar: AtomicBool,
    }

    const CHAVE: u8 = 0x5a;

    impl Cifra for Embaralha {
        fn cifrar(&self, claro: &[u8]) -> Option<Vec<u8>> {
            (!self.recusar.load(Ordering::Relaxed))
                .then(|| [b"CIFRADO:".as_slice(), &claro.iter().map(|byte| byte ^ CHAVE).collect::<Vec<_>>()].concat())
        }

        fn decifrar(&self, cifrado: &[u8]) -> Option<Vec<u8>> {
            let corpo = cifrado.strip_prefix(b"CIFRADO:")?;
            Some(corpo.iter().map(|byte| byte ^ CHAVE).collect())
        }
    }

    struct Pasta(PathBuf);

    impl Pasta {
        fn nova(nome: &str) -> Self {
            let pasta = std::env::temp_dir().join(format!("awikabot-teste-rascunhos-{}-{nome}", std::process::id()));
            let _ = fs::remove_dir_all(&pasta);
            Self(pasta)
        }

        fn arquivo(&self) -> PathBuf {
            self.0.join("dados").join("rascunhos.bin")
        }

        fn nomes(&self) -> Vec<String> {
            fs::read_dir(self.0.join("dados"))
                .map(|itens| itens.map(|item| item.expect("item").file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default()
        }
    }

    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn guarda(pasta: &Pasta) -> (GuardaDeRascunhos, Arc<Embaralha>) {
        let cifra = Arc::new(Embaralha::default());
        (GuardaDeRascunhos::new(pasta.arquivo(), cifra.clone()), cifra)
    }

    fn dona(dispositivo: &str) -> Dona {
        Dona { servidor: "https://bots.exemplo.com".into(), dispositivo: dispositivo.into() }
    }

    fn mapa(itens: &[(&str, &str)]) -> BTreeMap<String, String> {
        itens.iter().map(|(bot_id, texto)| ((*bot_id).to_owned(), (*texto).to_owned())).collect()
    }

    #[test]
    fn le_de_volta_o_que_gravou_sem_o_texto_as_claras_no_disco() {
        let pasta = Pasta::nova("ida-e-volta");
        let (guarda, _) = guarda(&pasta);
        assert_eq!(guarda.carregar(&dona("aparelho00000001")), BTreeMap::new(), "sem arquivo, nenhum rascunho");

        guarda.gravar(&dona("aparelho00000001"), [(BOT_A, "senha do banco: não mande"), (BOT_B, "olá")]).expect("gravar");
        assert_eq!(guarda.carregar(&dona("aparelho00000001")), mapa(&[(BOT_A, "senha do banco: não mande"), (BOT_B, "olá")]));
        let bytes = fs::read(pasta.arquivo()).expect("arquivo");
        let como_texto = String::from_utf8_lossy(&bytes);
        assert!(!como_texto.contains("senha do banco") && !como_texto.contains(BOT_A), "o arquivo vai cifrado");
        assert_eq!(pasta.nomes(), vec!["rascunhos.bin"], "o arquivo provisório não fica para trás");
    }

    #[test]
    fn rascunhos_de_outra_sessao_nao_sao_lidos_e_a_gravacao_da_atual_os_substitui() {
        let pasta = Pasta::nova("outra-sessao");
        let (guarda, _) = guarda(&pasta);
        guarda.gravar(&dona("aparelho00000001"), [(BOT_A, "da sessão antiga")]).expect("gravar");

        assert_eq!(guarda.carregar(&dona("aparelho00000002")), BTreeMap::new(), "outro pareamento");
        let outro_servidor = Dona { servidor: "https://outro.exemplo.com".into(), dispositivo: "aparelho00000001".into() };
        assert_eq!(guarda.carregar(&outro_servidor), BTreeMap::new(), "outro servidor");

        guarda.gravar(&dona("aparelho00000002"), [(BOT_B, "da sessão nova")]).expect("gravar");
        assert_eq!(guarda.carregar(&dona("aparelho00000002")), mapa(&[(BOT_B, "da sessão nova")]));
        assert_eq!(guarda.carregar(&dona("aparelho00000001")), BTreeMap::new(), "da sessão antiga não sobrou nada");
    }

    #[test]
    fn sem_rascunho_nenhum_nao_ha_arquivo() {
        let pasta = Pasta::nova("vazio");
        let (guarda, _) = guarda(&pasta);
        guarda.gravar(&dona("aparelho00000001"), [(BOT_A, "algo")]).expect("gravar");
        guarda.gravar(&dona("aparelho00000001"), [(BOT_A, ""), (BOT_B, "")]).expect("gravar vazio");
        assert!(!pasta.arquivo().exists());
        // Apagar o que não existe não é erro.
        guarda.apagar().expect("apagar sem arquivo");
    }

    #[test]
    fn apagar_tira_o_arquivo() {
        let pasta = Pasta::nova("apagar");
        let (guarda, _) = guarda(&pasta);
        guarda.gravar(&dona("aparelho00000001"), [(BOT_A, "algo")]).expect("gravar");
        guarda.apagar().expect("apagar");
        assert!(!pasta.arquivo().exists());
        assert_eq!(guarda.carregar(&dona("aparelho00000001")), BTreeMap::new());
    }

    #[test]
    fn com_a_cifra_recusando_nada_vai_ao_disco_e_o_arquivo_anterior_fica() {
        let pasta = Pasta::nova("cifra-recusa");
        let (guarda, cifra) = guarda(&pasta);
        guarda.gravar(&dona("aparelho00000001"), [(BOT_A, "primeiro")]).expect("gravar");
        cifra.recusar.store(true, Ordering::Relaxed);
        assert!(guarda.gravar(&dona("aparelho00000001"), [(BOT_A, "segundo")]).is_err());
        cifra.recusar.store(false, Ordering::Relaxed);
        assert_eq!(guarda.carregar(&dona("aparelho00000001")), mapa(&[(BOT_A, "primeiro")]));
        assert_eq!(pasta.nomes(), vec!["rascunhos.bin"]);
    }

    #[test]
    fn arquivo_que_nao_se_decifra_ou_fora_do_formato_nao_vira_rascunho() {
        let pasta = Pasta::nova("lixo");
        let (guarda, cifra) = guarda(&pasta);
        fs::create_dir_all(pasta.arquivo().parent().expect("pasta")).expect("criar");
        let da = dona("aparelho00000001");
        let cifrado = |texto: &str| cifra.cifrar(texto.as_bytes()).expect("cifrar");
        let casos: Vec<(&str, Vec<u8>)> = vec![
            (
                "às claras, sem cifra",
                br#"{"versao":1,"servidor":"https://bots.exemplo.com","dispositivo":"aparelho00000001","rascunhos":{}}"#.to_vec(),
            ),
            ("vazio", Vec::new()),
            ("não é JSON", cifrado("isto não é JSON")),
            (
                "outra versão",
                cifrado(
                    r#"{"versao":2,"servidor":"https://bots.exemplo.com","dispositivo":"aparelho00000001","rascunhos":{"bot0000000000001":"x"}}"#,
                ),
            ),
            (
                "rascunho que não é texto",
                cifrado(
                    r#"{"versao":1,"servidor":"https://bots.exemplo.com","dispositivo":"aparelho00000001","rascunhos":{"bot0000000000001":7}}"#,
                ),
            ),
        ];
        for (caso, bytes) in casos {
            fs::write(pasta.arquivo(), bytes).expect("gravar");
            assert_eq!(guarda.carregar(&da), BTreeMap::new(), "{caso}");
        }
    }

    #[test]
    fn bot_de_id_estranho_ou_texto_acima_do_limite_fica_de_fora() {
        let pasta = Pasta::nova("filtro");
        let (guarda, _) = guarda(&pasta);
        let da = dona("aparelho00000001");
        let no_limite = "😀".repeat(limites::TEXTO);
        let acima = "a".repeat(limites::TEXTO + 1);
        guarda
            .gravar(&da, [(BOT_A, no_limite.as_str()), (BOT_B, acima.as_str()), ("../../../etc/x", "fora"), ("BOT0000000000001", "fora")])
            .expect("gravar");
        assert_eq!(guarda.carregar(&da), mapa(&[(BOT_A, no_limite.as_str())]), "o limite conta caracteres, como o contrato");
    }

    #[test]
    fn arquivo_acima_do_teto_nao_e_lido() {
        let pasta = Pasta::nova("teto");
        let (guarda, _) = guarda(&pasta);
        fs::create_dir_all(pasta.arquivo().parent().expect("pasta")).expect("criar");
        let arquivo = fs::File::create(pasta.arquivo()).expect("criar");
        arquivo.set_len(TETO_DO_ARQUIVO + 1).expect("tamanho");
        assert_eq!(guarda.carregar(&dona("aparelho00000001")), BTreeMap::new());
    }
}
