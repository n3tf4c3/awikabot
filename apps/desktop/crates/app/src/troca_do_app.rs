//! A troca do app instalado pela versão nova, no macOS, e a reabertura depois de sair.
//!
//! No Windows quem troca o app é o instalador. No macOS não há instalador: o app é uma pasta
//! `.app`, e o próprio app põe a versão nova no lugar dele antes de sair. A versão nova é copiada
//! para a pasta do app em uso, com um nome provisório, e conferida ali, onde vai ficar: o que entra
//! no lugar do app é o que foi conferido. Só então o app em uso sai do lugar e a cópia entra; se a
//! cópia não entra, o app em uso volta. Por fim, um processo à parte espera o app sair e abre a
//! versão nova: o macOS não abre um segundo app do mesmo pacote enquanto o primeiro está aberto.
//!
//! A troca e o comando da reabertura não dependem do sistema, e os testes rodam em qualquer computador.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// O roteiro do processo que reabre o app: espera o processo `$1` sair, por até 30 segundos, e
/// abre o app em `$2`. O caminho chega como argumento, nunca dentro do texto do roteiro.
const ROTEIRO_DE_REABRIR: &str =
    "i=0; while /bin/kill -0 \"$1\" 2>/dev/null && [ \"$i\" -lt 150 ]; do /bin/sleep 0.2; i=$((i+1)); done; exec /usr/bin/open \"$2\"";

/// Troca o app em `atual` pelo que está em `novo`. `copiar` põe uma cópia de `novo` no lugar
/// indicado, e `conferir` a confere lá. Em qualquer falha antes da troca, `atual` fica como estava
/// e nada sobra ao lado dele.
pub fn trocar(
    novo: &Path,
    atual: &Path,
    copiar: impl FnOnce(&Path, &Path) -> io::Result<()>,
    conferir: impl FnOnce(&Path) -> Result<(), String>,
) -> io::Result<()> {
    let fora_de_um_app = || io::Error::other("o app em uso não está numa pasta .app");
    let nome = atual.file_name().and_then(|nome| nome.to_str()).and_then(|nome| nome.strip_suffix(".app")).ok_or_else(fora_de_um_app)?;
    // Uma pasta de verdade: trocar um atalho mexeria no lugar errado.
    if !std::fs::symlink_metadata(atual).is_ok_and(|tipo| tipo.is_dir()) {
        return Err(fora_de_um_app());
    }
    let pasta = atual.parent().ok_or_else(fora_de_um_app)?;
    let processo = std::process::id();
    let provisorio = pasta.join(format!(".{nome}-novo-{processo}.app"));
    let anterior = pasta.join(format!(".{nome}-anterior-{processo}.app"));
    // Sobras de uma tentativa anterior deste mesmo processo.
    let _ = std::fs::remove_dir_all(&provisorio);
    let _ = std::fs::remove_dir_all(&anterior);

    if let Err(erro) = copiar(novo, &provisorio).and_then(|()| conferir(&provisorio).map_err(io::Error::other)) {
        let _ = std::fs::remove_dir_all(&provisorio);
        return Err(erro);
    }
    if let Err(erro) = std::fs::rename(atual, &anterior) {
        let _ = std::fs::remove_dir_all(&provisorio);
        return Err(erro);
    }
    if let Err(erro) = std::fs::rename(&provisorio, atual) {
        let _ = std::fs::remove_dir_all(&provisorio);
        // O app em uso volta para o lugar dele.
        return match std::fs::rename(&anterior, atual) {
            Ok(()) => Err(erro),
            Err(_) => Err(io::Error::other(format!("{erro}; o app anterior ficou em {}", anterior.display()))),
        };
    }
    // O app que saiu não volta mais. O processo em uso continua com o que já leu dele.
    let _ = std::fs::remove_dir_all(&anterior);
    Ok(())
}

/// O comando que espera o processo `pid` sair e abre o app em `app`.
pub fn comando_de_reabrir(pid: u32, app: &Path) -> Command {
    let mut comando = Command::new("/bin/sh");
    comando.arg("-c").arg(ROTEIRO_DE_REABRIR).arg("awikabot-reabrir").arg(pid.to_string()).arg(app);
    comando
}

/// A pasta `.app` de um executável que mora em `<app>.app/Contents/MacOS/`.
pub fn app_do_executavel(executavel: &Path) -> Option<PathBuf> {
    let macos = executavel.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let no_lugar = macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app";
    no_lugar.then(|| app.to_owned())
}

/// Troca o app em uso pelo app `pronto`, conferido de novo no lugar onde vai ficar, e deixa a
/// reabertura marcada. Quem chama sai do app logo depois.
#[cfg(target_os = "macos")]
pub fn instalar_e_reabrir(
    pronto: &Path,
    politica: &crate::confianca::Politica,
    versao: awikabot_cliente::atualizacao::Versao,
) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    let executavel = std::env::current_exe()?.canonicalize()?;
    let atual = app_do_executavel(&executavel).ok_or_else(|| io::Error::other("o app não foi aberto de dentro de uma pasta .app"))?;
    trocar(pronto, &atual, crate::confianca::mac::copiar_app, |copia| {
        crate::confianca::conferir(copia, politica, versao).map_err(|recusa| recusa.to_string())
    })?;
    // Num grupo de processos próprio, para não sair junto com o app.
    comando_de_reabrir(std::process::id(), &atual)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod testes {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Uma pasta só deste teste, com um "app" dentro, apagada no fim.
    struct Pasta(PathBuf);

    impl Pasta {
        fn nova() -> Self {
            static CONTADOR: AtomicUsize = AtomicUsize::new(0);
            let nome = format!("awikabot-teste-troca-{}-{}", std::process::id(), CONTADOR.fetch_add(1, Ordering::Relaxed));
            let pasta = std::env::temp_dir().join(nome);
            let _ = std::fs::remove_dir_all(&pasta);
            std::fs::create_dir_all(&pasta).expect("criar a pasta do teste");
            Self(pasta)
        }

        /// Um app de mentira: uma pasta com um arquivo que diz a versão.
        fn app(&self, nome: &str, versao: &str) -> PathBuf {
            let app = self.0.join(nome);
            std::fs::create_dir_all(app.join("Contents")).expect("criar o app");
            std::fs::write(app.join("Contents/versao"), versao).expect("gravar a versão");
            app
        }

        fn itens(&self) -> Vec<String> {
            let mut nomes: Vec<String> = std::fs::read_dir(&self.0)
                .expect("ler a pasta")
                .map(|item| item.expect("item").file_name().to_string_lossy().into_owned())
                .collect();
            nomes.sort();
            nomes
        }
    }

    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn versao(app: &Path) -> String {
        std::fs::read_to_string(app.join("Contents/versao")).expect("ler a versão")
    }

    /// A cópia dos testes: a pasta e o arquivo da versão.
    fn copiar(de: &Path, para: &Path) -> io::Result<()> {
        std::fs::create_dir_all(para.join("Contents"))?;
        std::fs::copy(de.join("Contents/versao"), para.join("Contents/versao")).map(|_| ())
    }

    #[test]
    fn a_versao_nova_entra_no_lugar_do_app_e_nada_sobra() {
        let aplicativos = Pasta::nova();
        let atual = aplicativos.app("awikabot.app", "0.1.0");
        let baixados = Pasta::nova();
        let novo = baixados.app("awikabot-0.2.0.app", "0.2.0");
        let mut conferida = None;
        trocar(&novo, &atual, copiar, |copia| {
            // A conferência é da cópia, já ao lado do app em uso, e não do que foi baixado.
            assert_eq!(copia.parent(), atual.parent());
            assert_eq!(versao(copia), "0.2.0");
            conferida = Some(copia.to_owned());
            Ok(())
        })
        .expect("a troca");
        assert_eq!(versao(&atual), "0.2.0");
        assert_eq!(aplicativos.itens(), vec!["awikabot.app".to_owned()]);
        assert!(conferida.is_some_and(|copia| copia != atual && !copia.exists()), "a cópia conferida virou o app");
        assert_eq!(versao(&novo), "0.2.0", "o app baixado fica onde estava");
    }

    #[test]
    fn a_copia_recusada_na_conferencia_nao_entra_e_nao_sobra() {
        let aplicativos = Pasta::nova();
        let atual = aplicativos.app("awikabot.app", "0.1.0");
        let baixados = Pasta::nova();
        let novo = baixados.app("awikabot-0.2.0.app", "0.2.0");
        let erro = trocar(&novo, &atual, copiar, |_| Err("assinatura de outro time".into())).expect_err("recusada");
        assert!(erro.to_string().contains("assinatura de outro time"), "{erro}");
        assert_eq!(versao(&atual), "0.1.0");
        assert_eq!(aplicativos.itens(), vec!["awikabot.app".to_owned()]);
    }

    #[test]
    fn a_copia_que_falha_no_meio_nao_entra_e_nao_sobra() {
        let aplicativos = Pasta::nova();
        let atual = aplicativos.app("awikabot.app", "0.1.0");
        let baixados = Pasta::nova();
        let novo = baixados.app("awikabot-0.2.0.app", "0.2.0");
        let mut conferiu = false;
        let pela_metade = |_: &Path, para: &Path| {
            std::fs::create_dir_all(para.join("Contents"))?;
            Err(io::Error::other("disco cheio"))
        };
        assert!(
            trocar(&novo, &atual, pela_metade, |_| {
                conferiu = true;
                Ok(())
            })
            .is_err()
        );
        assert!(!conferiu, "nada é conferido sem cópia");
        assert_eq!(versao(&atual), "0.1.0");
        assert_eq!(aplicativos.itens(), vec!["awikabot.app".to_owned()]);
    }

    #[test]
    fn so_troca_um_app_numa_pasta_app_de_verdade() {
        let pasta = Pasta::nova();
        let novo = pasta.app("awikabot-0.2.0.app", "0.2.0");
        let mut copiou = false;
        // Uma pasta sem o nome de app, e um app que não existe.
        let sem_nome = pasta.app("awikabot", "0.1.0");
        for atual in [sem_nome.clone(), pasta.0.join("nao-existe.app")] {
            let copia = |_: &Path, _: &Path| {
                copiou = true;
                Ok(())
            };
            assert!(trocar(&novo, &atual, copia, |_| Ok(())).is_err(), "{}", atual.display());
        }
        assert!(!copiou);
        assert_eq!(versao(&sem_nome), "0.1.0");
    }

    #[test]
    fn o_app_vem_da_pasta_do_executavel() {
        let app = |caminho: &str| app_do_executavel(Path::new(caminho));
        assert_eq!(app("/Applications/awikabot.app/Contents/MacOS/awikabot"), Some(PathBuf::from("/Applications/awikabot.app")));
        assert_eq!(
            app("/Users/fulana/Aplicativos/awikabot.app/Contents/MacOS/awikabot"),
            Some(PathBuf::from("/Users/fulana/Aplicativos/awikabot.app"))
        );
        // Fora de um pacote: o executável de desenvolvimento, ou um lugar parecido que não é um app.
        for fora in [
            "/Users/fulana/awikabot/target/release/awikabot",
            "/Applications/awikabot/Contents/MacOS/awikabot",
            "/Applications/awikabot.app/Contents/awikabot",
            "awikabot",
        ] {
            assert_eq!(app(fora), None, "{fora}");
        }
    }

    #[test]
    fn o_caminho_do_app_vai_como_argumento_e_nao_dentro_do_roteiro() {
        let estranho = Path::new("/Applications/a\"; rm -rf ~; echo \"$(x).app");
        let comando = comando_de_reabrir(4321, estranho);
        assert_eq!(comando.get_program(), "/bin/sh");
        let argumentos: Vec<_> = comando.get_args().collect();
        assert_eq!(argumentos.len(), 5);
        assert_eq!(argumentos[0], "-c");
        assert_eq!(argumentos[1], ROTEIRO_DE_REABRIR);
        assert_eq!(argumentos[3], "4321");
        assert_eq!(argumentos[4], estranho.as_os_str());
        // O roteiro só usa os argumentos entre aspas, e não monta nenhum comando a partir deles.
        assert!(!ROTEIRO_DE_REABRIR.contains("eval") && ROTEIRO_DE_REABRIR.contains("open \"$2\""));
    }
}
