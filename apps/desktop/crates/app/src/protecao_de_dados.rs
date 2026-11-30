//! Onde o app guarda os rascunhos entre uma abertura e outra, e quem os cifra.
//!
//! No Windows, a cifra é a proteção de dados do sistema, presa à conta da pessoa: só ela, neste
//! computador, decifra o arquivo. Fora do Windows, e no build de desenvolvimento, os rascunhos
//! vivem só na memória, como antes.

use awikabot_cliente::guarda_de_rascunhos::GuardaDeRascunhos;

/// A guarda de rascunhos do app: na pasta de dados do app, ao lado das preferências. `None` fora
/// do Windows e no build de desenvolvimento, que não se mistura com o app instalado.
pub fn guarda_do_app() -> Option<GuardaDeRascunhos> {
    if cfg!(debug_assertions) {
        return None;
    }
    #[cfg(windows)]
    {
        let pasta = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("awikabot");
        Some(GuardaDeRascunhos::new(pasta.join("rascunhos.bin"), std::sync::Arc::new(plataforma::ProtecaoDaConta)))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
mod plataforma {
    use std::ptr;

    use awikabot_cliente::guarda_de_rascunhos::Cifra;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

    /// Mistura própria do app: outro programa da mesma conta que chame o sistema sem ela não
    /// decifra o arquivo de primeira. Não é segredo; a proteção é a da conta.
    const ENTROPIA: &[u8] = b"awikabot.desktop.rascunhos";

    /// A proteção de dados do Windows, presa à conta da pessoa neste computador.
    pub struct ProtecaoDaConta;

    fn blob(dados: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
        Some(CRYPT_INTEGER_BLOB { cbData: u32::try_from(dados.len()).ok()?, pbData: dados.as_ptr().cast_mut() })
    }

    /// Copia o que o sistema devolveu e devolve a memória a ele.
    fn tomar(saida: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if saida.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: o sistema devolveu `cbData` bytes em `pbData`, alocados com LocalAlloc, que são
        // copiados aqui e liberados uma vez só.
        let bytes = unsafe { std::slice::from_raw_parts(saida.pbData, saida.cbData as usize) }.to_vec();
        unsafe { LocalFree(saida.pbData.cast()) };
        bytes
    }

    impl Cifra for ProtecaoDaConta {
        fn cifrar(&self, claro: &[u8]) -> Option<Vec<u8>> {
            let (entrada, entropia) = (blob(claro)?, blob(ENTROPIA)?);
            let mut saida = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
            // SAFETY: os blobs de entrada apontam para fatias vivas durante a chamada; a saída é
            // preenchida pelo sistema e tomada logo depois. Sem janela: a chamada nunca pede nada à pessoa.
            let feito = unsafe {
                CryptProtectData(&entrada, ptr::null(), &entropia, ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut saida)
            };
            (feito != 0).then(|| tomar(saida))
        }

        fn decifrar(&self, cifrado: &[u8]) -> Option<Vec<u8>> {
            let (entrada, entropia) = (blob(cifrado)?, blob(ENTROPIA)?);
            let mut saida = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
            // SAFETY: como em `cifrar`; a descrição gravada junto não é pedida.
            let feito = unsafe {
                CryptUnprotectData(&entrada, ptr::null_mut(), &entropia, ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut saida)
            };
            (feito != 0).then(|| tomar(saida))
        }
    }

    #[cfg(test)]
    mod testes {
        use super::*;

        #[test]
        fn o_sistema_decifra_o_que_cifrou_e_o_cifrado_nao_leva_o_texto() {
            let claro = "rascunho com acento e emoji 😀".as_bytes();
            let cifrado = ProtecaoDaConta.cifrar(claro).expect("cifrar");
            assert!(!cifrado.windows(claro.len()).any(|trecho| trecho == claro), "o texto não aparece às claras");
            assert_eq!(ProtecaoDaConta.decifrar(&cifrado).as_deref(), Some(claro));
        }

        #[test]
        fn sem_a_mistura_do_app_ou_com_um_byte_trocado_nao_decifra() {
            let cifrado = ProtecaoDaConta.cifrar(b"segredo").expect("cifrar");
            let mut trocado = cifrado.clone();
            let meio = trocado.len() / 2;
            trocado[meio] ^= 0xff;
            assert_eq!(ProtecaoDaConta.decifrar(&trocado), None);

            // O mesmo cifrado, decifrado sem a mistura do app, como outro programa faria.
            let entrada = blob(&cifrado).expect("blob");
            let mut saida = CRYPT_INTEGER_BLOB { cbData: 0, pbData: ptr::null_mut() };
            let feito = unsafe {
                CryptUnprotectData(&entrada, ptr::null_mut(), ptr::null(), ptr::null(), ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut saida)
            };
            let decifrado = (feito != 0).then(|| tomar(saida));
            assert_eq!(decifrado, None);
            assert_eq!(ProtecaoDaConta.decifrar(b"nem chegou a ser cifrado"), None);
        }
    }
}
