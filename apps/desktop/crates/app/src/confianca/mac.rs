//! A regra do pacote de atualização no macOS.
//!
//! O pacote é a imagem de disco do app (`.dmg`), a mesma que a pessoa baixa. Antes de abri-la, o
//! macOS confere a assinatura dela, que tem de ser do time do app. Só então ela é montada, só para
//! leitura, e o app de dentro é copiado para fora e conferido. A conferência do app é um requisito
//! só, que o próprio macOS avalia contra o que a assinatura cobre: quem assinou, o identificador do
//! app e a versão gravada no `Info.plist`. Não há como a versão lida ser de um arquivo e a
//! assinatura, de outro, e um app antigo do mesmo time, assinado de verdade, não passa por versão
//! nova.
//!
//! Sem a conta de desenvolvedor da Apple não há time, e a regra do app não existe
//! (`Politica::do_app` devolve `None`): o atualizador do Mac fica desligado.
//!
//! A parte que é só texto, o time e o requisito, compila e é testada em qualquer sistema. A que
//! fala com o macOS, só nele.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use awikabot_cliente::atualizacao::Versao;

#[cfg(all(test, target_os = "macos"))]
pub use no_mac::apoio;
#[cfg(target_os = "macos")]
pub use no_mac::{conferir, conferir_pacote, copiar_app, preparar};

/// O identificador do time na conta de desenvolvedor da Apple, gravado em todo certificado
/// Developer ID dele. Sem a conta não há time, e o atualizador do Mac fica desligado. Trocar de
/// time pede antes uma versão que aceite os dois: sem ela, quem já instalou recusa a atualização.
const TIME_DA_APPLE: Option<&str> = None;
/// O identificador do app: o do `Info.plist`, que a assinatura usa como identificador do código.
const IDENTIFICADOR_DO_APP: &str = "com.awikabot.desktop";
/// O nome do app dentro da imagem de disco, e o que ele tem na pasta Aplicativos.
pub const NOME_DO_APP: &str = "awikabot.app";

/// O que a assinatura da imagem e a do app precisam ter para o pacote ser aceito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Politica {
    /// O trecho do requisito que diz quem assinou. Na regra do app: a cadeia da Apple, o tipo
    /// Developer ID do certificado e o time.
    pub assinante: String,
    /// O identificador do app, igual, letra por letra.
    pub identificador: String,
    /// Exigir a resposta da Apple sobre a revogação do certificado. Pede rede.
    pub conferir_revogacao: bool,
}

impl Politica {
    /// A regra do app de verdade. `None` enquanto não houver o time da conta da Apple.
    pub fn do_app() -> Option<Self> {
        TIME_DA_APPLE.and_then(Self::do_time)
    }

    /// A regra de um certificado Developer ID do time: emitido pela Apple, do tipo que assina apps
    /// distribuídos fora da loja, com o time no campo OU. `None` para um time fora do formato.
    fn do_time(time: &str) -> Option<Self> {
        // O time entra no texto do requisito: só letras maiúsculas e dígitos, no tamanho que a Apple usa.
        let valido = time.len() == 10 && time.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
        valido.then(|| Self {
            assinante: format!(
                "anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
                 and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"{time}\""
            ),
            identificador: IDENTIFICADOR_DO_APP.to_owned(),
            conferir_revogacao: true,
        })
    }

    /// O requisito da imagem de disco: só quem assinou.
    fn requisito_da_imagem(&self) -> String {
        format!("({})", self.assinante)
    }

    /// O requisito do app: quem assinou, o identificador e a versão gravada no `Info.plist`. A
    /// versão só tem números e pontos, e o identificador vem da regra, nunca da rede.
    fn requisito_do_app(&self, versao: Versao) -> String {
        format!("({}) and identifier \"{}\" and info [CFBundleShortVersionString] = \"{versao}\"", self.assinante, self.identificador)
    }
}

/// Uma regra que nenhum arquivo cumpre, para os testes do painel que não chegam a ter um pacote
/// assinado: o que for baixado com ela é recusado.
#[cfg(test)]
pub fn politica_de_ninguem() -> Politica {
    Politica { assinante: "never".into(), identificador: "com.awikabot.teste".into(), conferir_revogacao: false }
}

#[cfg(target_os = "macos")]
mod no_mac {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::str::FromStr;
    use std::sync::atomic::{AtomicU64, Ordering};

    use awikabot_cliente::atualizacao::Versao;
    use core_foundation::url::CFURL;
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};

    use super::{NOME_DO_APP, Politica};
    use crate::confianca::Recusa;

    /// O código do macOS para "o código não está assinado".
    const SEM_ASSINATURA: i32 = -67062;

    impl Politica {
        /// Como o app é conferido: a assinatura de todas as arquiteturas e de tudo o que o pacote
        /// traz dentro, com as regras mais estritas do macOS para pacotes, e sem atalho que leve
        /// para fora dele.
        fn opcoes_do_app(&self) -> Flags {
            let opcoes = Flags::STRICT_VALIDATE | Flags::CHECK_ALL_ARCHITECTURES | Flags::CHECK_NESTED_CODE | Flags::RESTRICT_SYMLINKS;
            if self.conferir_revogacao { opcoes | Flags::ENFORCE_REVOCATION_CHECKS } else { opcoes }
        }

        fn opcoes_da_imagem(&self) -> Flags {
            if self.conferir_revogacao { Flags::ENFORCE_REVOCATION_CHECKS } else { Flags::NONE }
        }
    }

    /// Pede ao macOS que confira a assinatura do que está em `caminho` contra o requisito.
    fn validar(caminho: &Path, pasta: bool, requisito: &str, opcoes: Flags) -> Result<(), Recusa> {
        let do_mac = |erro: security_framework::base::Error| match erro.code() {
            SEM_ASSINATURA => Recusa::SemAssinatura,
            codigo => Recusa::RecusadoPeloMac(codigo),
        };
        let requisito = SecRequirement::from_str(requisito).map_err(do_mac)?;
        let endereco = CFURL::from_path(caminho, pasta).ok_or(Recusa::SemApp)?;
        let codigo = SecStaticCode::from_path(&endereco, Flags::NONE).map_err(do_mac)?;
        codigo.check_validity(opcoes, &requisito).map_err(do_mac)
    }

    /// Uma pasta de verdade, e não um atalho que leve a outro lugar do disco.
    fn e_pasta(caminho: &Path) -> bool {
        std::fs::symlink_metadata(caminho).is_ok_and(|tipo| tipo.is_dir())
    }

    /// Confere o app numa pasta `.app` contra a regra, para a versão `versao`. Só `Ok` autoriza instalar.
    pub fn conferir(app: &Path, politica: &Politica, versao: Versao) -> Result<(), Recusa> {
        if !e_pasta(app) {
            return Err(Recusa::SemApp);
        }
        validar(app, true, &politica.requisito_do_app(versao), politica.opcoes_do_app())
    }

    /// Da imagem de disco baixada ao app pronto para instalar, em `destino`. A imagem só é aberta
    /// depois de conferido quem a assinou, e é desmontada em qualquer desfecho. O que fica é a
    /// cópia do app, conferida: em qualquer falha, nada fica em `destino`.
    pub fn preparar(imagem: &Path, destino: &Path, politica: &Politica, versao: Versao) -> Result<PathBuf, Recusa> {
        validar(imagem, false, &politica.requisito_da_imagem(), politica.opcoes_da_imagem())?;
        std::fs::create_dir_all(destino).map_err(|_| Recusa::SemApp)?;
        static COPIAS: AtomicU64 = AtomicU64::new(0);
        // Cada preparação copia para um nome só dela: duas janelas com a mesma versão não gravam
        // uma por cima da outra.
        let provisorio =
            destino.join(format!("awikabot-{versao}.{}-{}.part.app", std::process::id(), COPIAS.fetch_add(1, Ordering::Relaxed)));
        let copiado = {
            let montagem = Montagem::montar(imagem)?;
            copiar_app(&montagem.ponto.join(NOME_DO_APP), &provisorio)
            // A imagem é desmontada aqui, tenha a cópia dado certo ou não.
        };
        // O que vai ser instalado é a cópia: é ela que se confere.
        let conferido = copiado.map_err(|_| Recusa::SemApp).and_then(|()| conferir(&provisorio, politica, versao));
        if let Err(recusa) = conferido {
            let _ = std::fs::remove_dir_all(&provisorio);
            return Err(recusa);
        }
        // Um app pronto de uma tentativa anterior, com o mesmo nome, dá lugar ao que acabou de ser conferido.
        let pronto = destino.join(format!("awikabot-{versao}.app"));
        let _ = std::fs::remove_dir_all(&pronto);
        std::fs::rename(&provisorio, &pronto).map(|()| pronto).map_err(|_| {
            let _ = std::fs::remove_dir_all(&provisorio);
            Recusa::SemApp
        })
    }

    /// A conferência que o roteiro de release pede pela linha de comando: a imagem como ela é
    /// publicada, inteira, até o app de dentro. Nada fica no disco.
    pub fn conferir_pacote(imagem: &Path, politica: &Politica, versao: Versao) -> Result<(), Recusa> {
        let pasta = std::env::temp_dir().join(format!("awikabot-conferencia-{}", std::process::id()));
        let resultado = preparar(imagem, &pasta, politica, versao).map(|_| ());
        let _ = std::fs::remove_dir_all(&pasta);
        resultado
    }

    /// Copia um app inteiro, com a assinatura, pelo `ditto` do sistema. `para` não pode existir.
    pub fn copiar_app(de: &Path, para: &Path) -> std::io::Result<()> {
        // Um atalho no lugar do app levaria a cópia para outro lugar do disco.
        if !e_pasta(de) {
            return Err(std::io::Error::other("o que devia ser o app não é uma pasta"));
        }
        if std::fs::symlink_metadata(para).is_ok() {
            return Err(std::io::Error::other("o destino da cópia já existe"));
        }
        let estado = sem_conversa(Command::new("/usr/bin/ditto").arg(de).arg(para)).status()?;
        if estado.success() { Ok(()) } else { Err(std::io::Error::other(format!("a cópia do app terminou com {estado}"))) }
    }

    /// Um programa do sistema que não conversa: nada entra, e o que ele diz não vai a lugar nenhum.
    fn sem_conversa(comando: &mut Command) -> &mut Command {
        comando.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
    }

    /// A imagem montada, só para leitura, numa pasta própria. Desmonta ao sair de cena.
    struct Montagem {
        ponto: PathBuf,
    }

    impl Montagem {
        /// Sem aparecer no Finder e sem abrir nada. A pasta fica fora da de pacotes, para que a
        /// limpeza dela nunca entre numa imagem montada.
        fn montar(imagem: &Path) -> Result<Self, Recusa> {
            static MONTAGENS: AtomicU64 = AtomicU64::new(0);
            let ponto = std::env::temp_dir().join(format!(
                "awikabot-montagem-{}-{}",
                std::process::id(),
                MONTAGENS.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&ponto).map_err(|_| Recusa::SemApp)?;
            let montou = hdiutil(&["attach", "-readonly", "-nobrowse", "-noautoopen", "-quiet", "-mountpoint"], &[&ponto, imagem]);
            if montou {
                Ok(Self { ponto })
            } else {
                let _ = std::fs::remove_dir(&ponto);
                Err(Recusa::SemApp)
            }
        }
    }

    impl Drop for Montagem {
        fn drop(&mut self) {
            if !hdiutil(&["detach", "-quiet"], &[&self.ponto]) {
                hdiutil(&["detach", "-force", "-quiet"], &[&self.ponto]);
            }
            let _ = std::fs::remove_dir(&self.ponto);
        }
    }

    fn hdiutil(opcoes: &[&str], caminhos: &[&Path]) -> bool {
        sem_conversa(Command::new("/usr/bin/hdiutil").args(opcoes).args(caminhos)).status().is_ok_and(|estado| estado.success())
    }

    /// Apps e imagens de disco montados na hora, para os testes daqui e os do painel de atualização.
    /// A assinatura é a ad hoc, que não é de ninguém: a regra dos testes aceita qualquer assinante
    /// (`always`). O que se prova é o resto: a assinatura conferida, o identificador, a versão, a
    /// imagem aberta só depois de conferida, e nada sobrando no disco.
    #[cfg(test)]
    pub mod apoio {
        use std::path::{Path, PathBuf};
        use std::process::Command;

        use super::{NOME_DO_APP, Politica};

        /// O identificador dos apps de teste.
        pub const IDENTIFICADOR: &str = "com.awikabot.teste";

        /// Os testes que montam imagens rodam um por vez: a conferência de que nenhuma montagem
        /// sobrou não pode ver a de outro teste no meio do caminho.
        pub fn um_por_vez() -> std::sync::MutexGuard<'static, ()> {
            static VEZ: std::sync::Mutex<()> = std::sync::Mutex::new(());
            VEZ.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        pub fn de_qualquer_um() -> Politica {
            Politica { assinante: "always".into(), identificador: IDENTIFICADOR.into(), conferir_revogacao: false }
        }

        fn rodar(comando: &mut Command) {
            let saida = comando.output().expect("rodar o programa do sistema");
            assert!(saida.status.success(), "{comando:?}: {}", String::from_utf8_lossy(&saida.stderr));
        }

        pub fn assinar(caminho: &Path) {
            rodar(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(caminho));
        }

        /// Um app mínimo em `pasta`: o `true` do sistema como executável e um `Info.plist` com o
        /// identificador e a versão dados. Sem assinatura.
        pub fn app_sem_assinatura(pasta: &Path, identificador: &str, versao: &str) -> PathBuf {
            let app = pasta.join(NOME_DO_APP);
            std::fs::create_dir_all(app.join("Contents/MacOS")).expect("criar o app");
            std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/teste")).expect("copiar o executável");
            let plist = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>{identificador}</string>
  <key>CFBundleExecutable</key><string>teste</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{versao}</string>
  <key>CFBundleVersion</key><string>{versao}</string>
</dict>
</plist>
"#
            );
            std::fs::write(app.join("Contents/Info.plist"), plist).expect("gravar o Info.plist");
            app
        }

        pub fn app_assinado(pasta: &Path, identificador: &str, versao: &str) -> PathBuf {
            let app = app_sem_assinatura(pasta, identificador, versao);
            assinar(&app);
            app
        }

        /// Uma imagem de disco em `pasta`, com o que está em `conteudo`, assinada ou não.
        pub fn imagem(pasta: &Path, conteudo: &Path, assinada: bool) -> PathBuf {
            let dmg = pasta.join("pacote.dmg");
            rodar(
                Command::new("/usr/bin/hdiutil")
                    .args(["create", "-quiet", "-volname", "teste", "-fs", "HFS+", "-format", "UDZO", "-srcfolder"])
                    .arg(conteudo)
                    .arg(&dmg),
            );
            if assinada {
                assinar(&dmg);
            }
            dmg
        }

        /// A imagem assinada, em `pasta`, de um app de teste na versão dada.
        pub fn imagem_com_app(pasta: &Path, versao: &str) -> PathBuf {
            let conteudo = pasta.join("conteudo");
            std::fs::create_dir_all(&conteudo).expect("criar o conteúdo");
            app_assinado(&conteudo, IDENTIFICADOR, versao);
            imagem(pasta, &conteudo, true)
        }
    }

    #[cfg(test)]
    mod testes {
        use std::sync::atomic::AtomicUsize;

        use super::apoio::*;
        use super::*;

        const V: Versao = Versao { maior: 0, menor: 2, correcao: 0 };

        /// Uma pasta só deste teste, apagada no fim.
        struct Pasta(PathBuf);

        impl Pasta {
            fn nova() -> Self {
                static CONTADOR: AtomicUsize = AtomicUsize::new(0);
                let nome = format!("awikabot-teste-mac-{}-{}", std::process::id(), CONTADOR.fetch_add(1, Ordering::Relaxed));
                let pasta = std::env::temp_dir().join(nome);
                let _ = std::fs::remove_dir_all(&pasta);
                std::fs::create_dir_all(&pasta).expect("criar a pasta do teste");
                Self(pasta)
            }

            fn itens(&self, sub: &str) -> Vec<String> {
                let Ok(itens) = std::fs::read_dir(self.0.join(sub)) else { return Vec::new() };
                let mut nomes: Vec<String> = itens.map(|item| item.expect("item").file_name().to_string_lossy().into_owned()).collect();
                nomes.sort();
                nomes
            }
        }

        impl Drop for Pasta {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        /// As montagens deste processo que ficaram para trás.
        fn montagens_que_sobraram() -> Vec<String> {
            let prefixo = format!("awikabot-montagem-{}-", std::process::id());
            std::fs::read_dir(std::env::temp_dir())
                .expect("ler a pasta temporária")
                .filter_map(|item| Some(item.ok()?.file_name().to_string_lossy().into_owned()))
                .filter(|nome| nome.starts_with(&prefixo))
                .collect()
        }

        #[test]
        fn o_requisito_do_app_de_verdade_e_um_requisito_que_o_macos_entende() {
            let do_time = Politica::do_time("ABCDE12345").expect("time no formato");
            for requisito in [do_time.requisito_da_imagem(), do_time.requisito_do_app(V)] {
                assert!(SecRequirement::from_str(&requisito).is_ok(), "{requisito}");
            }
        }

        #[test]
        fn o_app_assinado_com_o_identificador_e_a_versao_esperados_passa() {
            let pasta = Pasta::nova();
            let app = app_assinado(&pasta.0, "com.awikabot.teste", "0.2.0");
            assert_eq!(conferir(&app, &de_qualquer_um(), V), Ok(()));
        }

        #[test]
        fn outra_versao_outro_app_ou_outro_assinante_nao_passam() {
            let pasta = Pasta::nova();
            let app = app_assinado(&pasta.0, "com.awikabot.teste", "0.2.0");
            for versao in [Versao { correcao: 1, ..V }, Versao { menor: 1, ..V }, Versao { maior: 1, ..V }] {
                let recusa = conferir(&app, &de_qualquer_um(), versao);
                assert!(matches!(recusa, Err(Recusa::RecusadoPeloMac(_))), "{versao}: {recusa:?}");
            }
            let outro_app = Politica { identificador: "com.awikabot.outro".into(), ..de_qualquer_um() };
            assert!(matches!(conferir(&app, &outro_app, V), Err(Recusa::RecusadoPeloMac(_))));
            // A assinatura ad hoc não é Developer ID de time nenhum.
            let do_time = Politica { conferir_revogacao: false, ..Politica::do_time("ABCDE12345").expect("time") };
            let do_time = Politica { identificador: "com.awikabot.teste".into(), ..do_time };
            assert!(matches!(conferir(&app, &do_time, V), Err(Recusa::RecusadoPeloMac(_))));
        }

        #[test]
        fn app_alterado_depois_de_assinado_ou_sem_assinatura_nao_passa() {
            let pasta = Pasta::nova();
            let app = app_assinado(&pasta.0, "com.awikabot.teste", "0.2.0");
            // O Info.plist é selado pela assinatura: um espaço a mais e ela não vale.
            let plist = app.join("Contents/Info.plist");
            let mut texto = std::fs::read_to_string(&plist).expect("ler o Info.plist");
            texto.push(' ');
            std::fs::write(&plist, texto).expect("alterar o Info.plist");
            assert!(matches!(conferir(&app, &de_qualquer_um(), V), Err(Recusa::RecusadoPeloMac(_))));
            // Um arquivo a mais dentro do app, depois de assinado, também não.
            let outra = Pasta::nova();
            let app = app_assinado(&outra.0, "com.awikabot.teste", "0.2.0");
            std::fs::create_dir_all(app.join("Contents/Resources")).expect("criar a pasta");
            std::fs::write(app.join("Contents/Resources/intruso.txt"), "não estava aqui").expect("gravar");
            assert!(matches!(conferir(&app, &de_qualquer_um(), V), Err(Recusa::RecusadoPeloMac(_))));

            let sem = Pasta::nova();
            let app = app_sem_assinatura(&sem.0, "com.awikabot.teste", "0.2.0");
            let recusa = conferir(&app, &de_qualquer_um(), V);
            assert!(matches!(recusa, Err(Recusa::SemAssinatura | Recusa::RecusadoPeloMac(_))), "{recusa:?}");
        }

        #[test]
        fn atalho_no_lugar_do_app_nao_passa_nem_e_copiado() {
            let pasta = Pasta::nova();
            let app = app_assinado(&pasta.0, "com.awikabot.teste", "0.2.0");
            let atalho = pasta.0.join("atalho.app");
            std::os::unix::fs::symlink(&app, &atalho).expect("criar o atalho");
            assert_eq!(conferir(&atalho, &de_qualquer_um(), V), Err(Recusa::SemApp));
            assert!(copiar_app(&atalho, &pasta.0.join("copia.app")).is_err());
            assert!(!pasta.0.join("copia.app").exists());
        }

        #[test]
        fn preparar_tira_o_app_conferido_da_imagem_e_desmonta() {
            let _vez = um_por_vez();
            let pasta = Pasta::nova();
            let dmg = imagem_com_app(&pasta.0, "0.2.0");
            let destino = pasta.0.join("atualizacoes");
            let pronto = preparar(&dmg, &destino, &de_qualquer_um(), V).expect("o app sai da imagem");
            assert_eq!(pronto, destino.join("awikabot-0.2.0.app"));
            assert_eq!(pasta.itens("atualizacoes"), vec!["awikabot-0.2.0.app".to_owned()]);
            assert_eq!(conferir(&pronto, &de_qualquer_um(), V), Ok(()), "a cópia continua assinada");
            assert_eq!(montagens_que_sobraram(), Vec::<String>::new());
            // De novo, para a mesma versão: o pronto anterior dá lugar ao novo, e só ele fica.
            assert_eq!(preparar(&dmg, &destino, &de_qualquer_um(), V), Ok(pronto));
            assert_eq!(pasta.itens("atualizacoes"), vec!["awikabot-0.2.0.app".to_owned()]);
            assert_eq!(conferir_pacote(&dmg, &de_qualquer_um(), V), Ok(()));
        }

        #[test]
        fn imagem_sem_assinatura_nao_e_nem_aberta() {
            let _vez = um_por_vez();
            let pasta = Pasta::nova();
            let conteudo = pasta.0.join("conteudo");
            std::fs::create_dir_all(&conteudo).expect("criar o conteúdo");
            app_assinado(&conteudo, "com.awikabot.teste", "0.2.0");
            let dmg = imagem(&pasta.0, &conteudo, false);
            let destino = pasta.0.join("atualizacoes");
            let recusa = preparar(&dmg, &destino, &de_qualquer_um(), V);
            assert!(matches!(recusa, Err(Recusa::SemAssinatura | Recusa::RecusadoPeloMac(_))), "{recusa:?}");
            assert!(!destino.exists(), "nada foi copiado");
            assert_eq!(montagens_que_sobraram(), Vec::<String>::new());
        }

        #[test]
        fn imagem_com_o_app_de_outra_versao_ou_sem_o_app_e_recusada_e_nada_fica() {
            let _vez = um_por_vez();
            let pasta = Pasta::nova();
            // Uma imagem assinada de verdade, de uma versão antiga do app.
            let dmg = imagem_com_app(&pasta.0, "0.1.0");
            let destino = pasta.0.join("atualizacoes");
            assert!(matches!(preparar(&dmg, &destino, &de_qualquer_um(), V), Err(Recusa::RecusadoPeloMac(_))));
            assert_eq!(pasta.itens("atualizacoes"), Vec::<String>::new());

            // Uma imagem assinada que não traz o app.
            let outra = Pasta::nova();
            let conteudo = outra.0.join("conteudo");
            std::fs::create_dir_all(&conteudo).expect("criar o conteúdo");
            std::fs::write(conteudo.join("leia-me.txt"), "nada de app aqui").expect("gravar");
            let sem_app = imagem(&outra.0, &conteudo, true);
            assert_eq!(preparar(&sem_app, &destino, &de_qualquer_um(), V), Err(Recusa::SemApp));
            assert_eq!(pasta.itens("atualizacoes"), Vec::<String>::new());

            // Um arquivo que nem é imagem de disco.
            let falso = outra.0.join("falso.dmg");
            std::fs::write(&falso, "isto nem e uma imagem de disco").expect("gravar");
            assert!(preparar(&falso, &destino, &de_qualquer_um(), V).is_err());
            assert_eq!(pasta.itens("atualizacoes"), Vec::<String>::new());
            assert_eq!(montagens_que_sobraram(), Vec::<String>::new());
        }
    }
}

#[cfg(test)]
mod testes {
    //! O texto da regra, em qualquer sistema.

    use super::*;

    const V: Versao = Versao { maior: 0, menor: 2, correcao: 0 };

    #[test]
    fn o_time_so_entra_no_formato_da_apple() {
        assert!(Politica::do_time("ABCDE12345").is_some());
        for ruim in ["", "abcde12345", "ABCDE1234", "ABCDE123456", "ABCDE 2345", "ABCDE1234\"", "ABCDE1234)", "ÁBCDE12345"] {
            assert_eq!(Politica::do_time(ruim), None, "{ruim:?}");
        }
    }

    #[test]
    fn um_time_configurado_fora_do_formato_nao_desliga_o_atualizador_calado() {
        // Sem time, não há regra. Com time, ele tem de valer: senão o atualizador ficaria desligado
        // sem ninguém perceber.
        match TIME_DA_APPLE {
            None => assert_eq!(Politica::do_app(), None),
            Some(time) => assert!(Politica::do_app().is_some(), "o time {time:?} não está no formato da Apple"),
        }
    }

    #[test]
    fn a_regra_do_time_exige_developer_id_o_time_o_app_e_a_versao() {
        let do_time = Politica::do_time("ABCDE12345").expect("time no formato");
        assert!(do_time.conferir_revogacao);
        assert_eq!(do_time.identificador, "com.awikabot.desktop");
        let requisito = do_time.requisito_do_app(V);
        for trecho in [
            "anchor apple generic",
            // Emitido pela autoridade Developer ID da Apple, e do tipo que assina apps fora da loja.
            "certificate 1[field.1.2.840.113635.100.6.2.6] exists",
            "certificate leaf[field.1.2.840.113635.100.6.1.13] exists",
            "certificate leaf[subject.OU] = \"ABCDE12345\"",
            "identifier \"com.awikabot.desktop\"",
            "info [CFBundleShortVersionString] = \"0.2.0\"",
        ] {
            assert!(requisito.contains(trecho), "falta {trecho:?} em {requisito}");
        }
        // O assinante vai entre parênteses: um "or" dentro dele não escaparia do resto.
        assert!(requisito.starts_with('(') && do_time.requisito_da_imagem().starts_with('('), "{requisito}");
        assert!(!do_time.requisito_da_imagem().contains("identifier"), "a imagem não tem o identificador do app");
    }
}
