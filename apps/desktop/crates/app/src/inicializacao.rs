//! Abrir o app quando a pessoa entra no computador, a pedido dela, pelo menu do ícone.
//!
//! - **Windows**, "Abrir com o Windows": um valor na chave `Run` do usuário, com o nome da
//!   identidade do app, que abre o executável direto na bandeja. O instalador nunca grava, e o
//!   desinstalador tira (`instalador.iss`).
//! - **macOS**, "Abrir ao entrar no Mac": o próprio app como item de login, pelo serviço do
//!   sistema para isso (`SMAppService`, do macOS 13 em diante). O app abre com a janela, como o
//!   macOS abre os itens de login. Apagar o app tira o item.
//!
//! Só existe no build de release, e no macOS só no app aberto do pacote: o de desenvolvimento
//! gravaria na inicialização o executável da pasta de build.

// Fora do Windows, a parte do registro só é usada pelos testes.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::Path;

/// A opção com que o Windows abre o app na entrada da sessão: sem janela, só o ícone na bandeja.
pub const OPCAO_NA_BANDEJA: &str = "--na-bandeja";

/// O texto da opção no menu do ícone.
pub const NO_MENU: &str = if cfg!(target_os = "macos") { "Abrir ao entrar no Mac" } else { "Abrir com o Windows" };

/// A chave do registro, dentro do usuário, onde o Windows procura o que abrir na entrada.
#[cfg(windows)]
const CHAVE_DO_WINDOWS: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// A linha que o Windows roda: o executável entre aspas, que o caminho pode ter espaço, e a opção.
pub fn comando(executavel: &Path) -> String {
    format!("\"{}\" {OPCAO_NA_BANDEJA}", executavel.display())
}

/// Onde fica o pedido de abrir na entrada. No Windows, nos testes, a chave é uma criada pelo
/// próprio teste.
#[derive(Debug, Clone)]
pub struct Inicializacao {
    como: Como,
}

#[derive(Debug, Clone)]
enum Como {
    /// Um valor no registro do Windows: a chave, o nome do valor e a linha que ele deve ter.
    Registro { chave: String, nome: String, comando: String },
    /// O app como item de login do macOS.
    #[cfg(target_os = "macos")]
    ItemDeLogin,
}

impl Inicializacao {
    pub fn nova(chave: &str, nome: &str, executavel: &Path) -> Self {
        Self { como: Como::Registro { chave: chave.to_owned(), nome: nome.to_owned(), comando: comando(executavel) } }
    }

    /// A do app instalado. `None` no build de desenvolvimento, no macOS fora do pacote, e nos
    /// outros sistemas.
    pub fn do_app(identidade: &str) -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        #[cfg(windows)]
        {
            let executavel = std::env::current_exe().ok()?;
            Some(Self::nova(CHAVE_DO_WINDOWS, identidade, &executavel))
        }
        #[cfg(target_os = "macos")]
        {
            let _ = identidade;
            item_de_login::do_pacote().then_some(Self { como: Como::ItemDeLogin })
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = identidade;
            None
        }
    }

    /// No Windows, ligada é o valor existir com a linha deste executável. Um valor com outra
    /// linha, deixado por uma instalação noutro lugar, não conta: ligar o troca por esta. No
    /// macOS, é o item de login estar valendo.
    pub fn ligada(&self) -> bool {
        match &self.como {
            Como::Registro { chave, nome, comando } => registro::ler(chave, nome).is_some_and(|lido| lido == *comando),
            #[cfg(target_os = "macos")]
            Como::ItemDeLogin => item_de_login::ligado(),
        }
    }

    pub fn ligar(&self) -> std::io::Result<()> {
        match &self.como {
            Como::Registro { chave, nome, comando } => registro::gravar(chave, nome, comando),
            #[cfg(target_os = "macos")]
            Como::ItemDeLogin => item_de_login::ligar(),
        }
    }

    pub fn desligar(&self) -> std::io::Result<()> {
        match &self.como {
            Como::Registro { chave, nome, .. } => registro::apagar(chave, nome),
            #[cfg(target_os = "macos")]
            Como::ItemDeLogin => item_de_login::desligar(),
        }
    }

    /// Troca o estado e devolve o novo, lido de volta do registro.
    pub fn alternar(&self) -> std::io::Result<bool> {
        if self.ligada() {
            self.desligar()?
        } else {
            self.ligar()?
        }
        Ok(self.ligada())
    }
}

#[cfg(windows)]
mod registro {
    use std::io;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
    };

    fn largo(texto: &str) -> Vec<u16> {
        texto.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn erro(codigo: u32) -> io::Error {
        io::Error::from_raw_os_error(codigo as i32)
    }

    /// O texto do valor, ou `None` se ele não existe ou não é texto.
    pub fn ler(chave: &str, nome: &str) -> Option<String> {
        let (chave, nome) = (largo(chave), largo(nome));
        let mut tamanho: u32 = 0;
        // SAFETY: os dois textos terminam em zero e vivem até o fim das chamadas. A primeira só
        // pergunta o tamanho (sem destino); a segunda escreve no máximo `tamanho` bytes em
        // `destino`, que tem pelo menos isso.
        unsafe {
            let codigo = RegGetValueW(
                HKEY_CURRENT_USER,
                chave.as_ptr(),
                nome.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut tamanho,
            );
            if codigo != ERROR_SUCCESS || tamanho == 0 {
                return None;
            }
            let mut destino = vec![0u16; (tamanho as usize).div_ceil(2)];
            let codigo = RegGetValueW(
                HKEY_CURRENT_USER,
                chave.as_ptr(),
                nome.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                destino.as_mut_ptr().cast(),
                &mut tamanho,
            );
            if codigo != ERROR_SUCCESS {
                return None;
            }
            let fim = destino.iter().position(|&unidade| unidade == 0).unwrap_or(destino.len());
            Some(String::from_utf16_lossy(&destino[..fim]))
        }
    }

    pub fn gravar(chave: &str, nome: &str, texto: &str) -> io::Result<()> {
        let (chave, nome, texto) = (largo(chave), largo(nome), largo(texto));
        let mut aberta: HKEY = std::ptr::null_mut();
        // SAFETY: os textos terminam em zero e vivem até o fim das chamadas; `aberta` recebe a
        // chave e é fechada antes de sair; o tamanho dado é o do texto em bytes, com o zero final.
        unsafe {
            let codigo = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                chave.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut aberta,
                std::ptr::null_mut(),
            );
            if codigo != ERROR_SUCCESS {
                return Err(erro(codigo));
            }
            let codigo = RegSetValueExW(aberta, nome.as_ptr(), 0, REG_SZ, texto.as_ptr().cast(), (texto.len() * 2) as u32);
            RegCloseKey(aberta);
            if codigo != ERROR_SUCCESS { Err(erro(codigo)) } else { Ok(()) }
        }
    }

    /// Tira o valor. Já não existir é o mesmo que tirar.
    pub fn apagar(chave: &str, nome: &str) -> io::Result<()> {
        let (chave, nome) = (largo(chave), largo(nome));
        // SAFETY: os dois textos terminam em zero e vivem até o fim da chamada.
        let codigo = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, chave.as_ptr(), nome.as_ptr()) };
        match codigo {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            outro => Err(erro(outro)),
        }
    }
}

/// O app como item de login do macOS, pelo `SMAppService` do framework ServiceManagement, que
/// não tem crate: as chamadas vão pelo runtime do Objective-C.
#[cfg(target_os = "macos")]
mod item_de_login {
    use std::io;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSBundle;

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    /// O identificador do pacote do app (`distribuicao/macos/Info.plist`).
    const IDENTIFICADOR: &str = "com.awikabot.desktop";
    /// `SMAppServiceStatusEnabled`: o item vale e abre o app na entrada.
    const LIGADO: isize = 1;
    /// `SMAppServiceStatusRequiresApproval`: registrado, à espera de a pessoa permitir nos Ajustes.
    const A_ESPERA_DA_PESSOA: isize = 2;

    /// O app foi aberto do pacote dele, e não de um executável solto.
    pub fn do_pacote() -> bool {
        NSBundle::mainBundle().bundleIdentifier().is_some_and(|identificador| identificador.to_string() == IDENTIFICADOR)
    }

    fn classe() -> Option<&'static AnyClass> {
        AnyClass::get(c"SMAppService")
    }

    /// O serviço do próprio app (`+[SMAppService mainAppService]`), do macOS 13 em diante.
    fn servico() -> Option<Retained<AnyObject>> {
        // SAFETY: método de classe sem argumentos, que devolve um objeto.
        unsafe { msg_send![classe()?, mainAppService] }
    }

    fn situacao() -> Option<isize> {
        let servico = servico()?;
        // SAFETY: `status` não tem argumentos e devolve um NSInteger.
        Some(unsafe { msg_send![&servico, status] })
    }

    pub fn ligado() -> bool {
        situacao() == Some(LIGADO)
    }

    fn sem_servico() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, "o macOS não tem o serviço de itens de login (pede o 13 ou mais novo)")
    }

    pub fn ligar() -> io::Result<()> {
        let servico = servico().ok_or_else(sem_servico)?;
        // SAFETY: o argumento é o ponteiro opcional para o erro, que não é pedido.
        let feito: bool = unsafe { msg_send![&servico, registerAndReturnError: std::ptr::null_mut::<*mut AnyObject>()] };
        if situacao() == Some(A_ESPERA_DA_PESSOA) {
            // O macOS pede que a pessoa permita o item nos Ajustes do Sistema: eles abrem no lugar.
            if let Some(classe) = classe() {
                // SAFETY: método de classe sem argumentos e sem retorno.
                let _: () = unsafe { msg_send![classe, openSystemSettingsLoginItems] };
            }
            return Ok(());
        }
        if feito { Ok(()) } else { Err(io::Error::other("o macOS recusou o item de login")) }
    }

    pub fn desligar() -> io::Result<()> {
        let servico = servico().ok_or_else(sem_servico)?;
        if !matches!(situacao(), Some(LIGADO | A_ESPERA_DA_PESSOA)) {
            return Ok(());
        }
        // SAFETY: como em `ligar`.
        let feito: bool = unsafe { msg_send![&servico, unregisterAndReturnError: std::ptr::null_mut::<*mut AnyObject>()] };
        if feito { Ok(()) } else { Err(io::Error::other("o macOS não tirou o item de login")) }
    }
}

#[cfg(not(windows))]
mod registro {
    use std::io;

    pub fn ler(_chave: &str, _nome: &str) -> Option<String> {
        None
    }

    pub fn gravar(_chave: &str, _nome: &str, _texto: &str) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "só no Windows"))
    }

    pub fn apagar(_chave: &str, _nome: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_linha_poe_o_executavel_entre_aspas_e_abre_na_bandeja() {
        let linha = comando(Path::new(r"C:\Users\Uma Pessoa\AppData\Local\Programs\awikabot\awikabot.exe"));
        assert_eq!(linha, r#""C:\Users\Uma Pessoa\AppData\Local\Programs\awikabot\awikabot.exe" --na-bandeja"#);
    }

    #[test]
    fn o_build_de_desenvolvimento_nao_mexe_na_inicializacao() {
        if cfg!(debug_assertions) {
            assert!(Inicializacao::do_app("awikabot.desktop").is_none());
        }
    }

    /// Uma chave do usuário só deste teste, apagada no fim, também se o teste falhar.
    #[cfg(windows)]
    struct ChaveDeTeste(String);

    #[cfg(windows)]
    impl ChaveDeTeste {
        fn nova(nome: &str) -> Self {
            Self(format!(r"Software\awikabot-teste-{}-{nome}", std::process::id()))
        }
    }

    #[cfg(windows)]
    impl Drop for ChaveDeTeste {
        fn drop(&mut self) {
            use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
            let largo: Vec<u16> = self.0.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: o texto termina em zero e vive até o fim da chamada. A chave é só deste teste.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, largo.as_ptr()) };
        }
    }

    #[cfg(windows)]
    #[test]
    fn ligar_grava_a_linha_deste_executavel_e_desligar_tira() {
        let chave = ChaveDeTeste::nova("ligar");
        let executavel = Path::new(r"C:\Programas\awikabot\awikabot.exe");
        let inicializacao = Inicializacao::nova(&chave.0, "awikabot.desktop", executavel);
        assert!(!inicializacao.ligada(), "a chave do teste começa vazia");
        // Desligar o que não está ligado não é erro.
        inicializacao.desligar().expect("desligar sem valor");

        inicializacao.ligar().expect("ligar");
        assert!(inicializacao.ligada());
        assert_eq!(registro::ler(&chave.0, "awikabot.desktop").as_deref(), Some(comando(executavel).as_str()));

        inicializacao.desligar().expect("desligar");
        assert!(!inicializacao.ligada());
        assert_eq!(registro::ler(&chave.0, "awikabot.desktop"), None);
    }

    #[cfg(windows)]
    #[test]
    fn um_valor_com_outra_linha_nao_conta_como_ligado_e_alternar_o_troca() {
        let chave = ChaveDeTeste::nova("outra-linha");
        let antiga = Inicializacao::nova(&chave.0, "awikabot.desktop", Path::new(r"D:\antigo\awikabot.exe"));
        antiga.ligar().expect("valor de outra instalação");
        let atual = Inicializacao::nova(&chave.0, "awikabot.desktop", Path::new(r"C:\novo\awikabot.exe"));
        assert!(!atual.ligada(), "a linha gravada aponta para outro executável");

        assert!(atual.alternar().expect("alternar para ligado"), "ligar troca a linha pela deste executável");
        assert!(atual.ligada() && !antiga.ligada());
        assert!(!atual.alternar().expect("alternar para desligado"));
        assert_eq!(registro::ler(&chave.0, "awikabot.desktop"), None, "desligar tira o valor, qualquer que fosse a linha");
    }

    #[cfg(windows)]
    #[test]
    fn so_mexe_no_proprio_valor() {
        let chave = ChaveDeTeste::nova("vizinho");
        registro::gravar(&chave.0, "outro.programa", "\"C:\\outro.exe\"").expect("valor de outro programa");
        let inicializacao = Inicializacao::nova(&chave.0, "awikabot.desktop", Path::new(r"C:\a\awikabot.exe"));
        inicializacao.ligar().expect("ligar");
        inicializacao.desligar().expect("desligar");
        assert_eq!(registro::ler(&chave.0, "outro.programa").as_deref(), Some("\"C:\\outro.exe\""));
    }
}
