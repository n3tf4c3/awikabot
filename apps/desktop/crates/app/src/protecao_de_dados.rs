//! Onde o app guarda os rascunhos entre uma abertura e outra, e quem os cifra.
//!
//! No Windows, a cifra é a proteção de dados do sistema, presa à conta da pessoa: só ela, neste
//! computador, decifra o arquivo. No macOS, o arquivo vai cifrado com AES-256-GCM por uma chave
//! aleatória que mora nas Chaves, também da conta da pessoa. Nos outros sistemas, e no build de
//! desenvolvimento, os rascunhos vivem só na memória, como antes.

use awikabot_cliente::guarda_de_rascunhos::GuardaDeRascunhos;

/// A pasta de dados do app instalado: as preferências, os rascunhos e os pacotes de atualização.
/// No Windows, `%LOCALAPPDATA%\awikabot`. No macOS, a pasta de suporte do app, com o identificador
/// do pacote, dentro da Biblioteca da pessoa, que só a conta dela lê. `None` nos outros sistemas.
pub fn pasta_de_dados() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("awikabot"))
    }
    #[cfg(target_os = "macos")]
    {
        let casa = std::path::PathBuf::from(std::env::var_os("HOME")?);
        casa.is_absolute().then(|| casa.join("Library/Application Support/com.awikabot.desktop"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// A guarda de rascunhos do app, na pasta de dados dele. `None` fora do Windows e do macOS, e no
/// build de desenvolvimento, que não se mistura com o app instalado.
pub fn guarda_do_app() -> Option<GuardaDeRascunhos> {
    if cfg!(debug_assertions) {
        return None;
    }
    #[cfg(windows)]
    {
        // Ao lado das preferências.
        let pasta = pasta_de_dados()?;
        Some(GuardaDeRascunhos::new(pasta.join("rascunhos.bin"), std::sync::Arc::new(plataforma::ProtecaoDaConta)))
    }
    #[cfg(target_os = "macos")]
    {
        let pasta = pasta_de_dados()?;
        let cifra = chave_guardada::CifraComChave::new(chave_guardada::NasChaves);
        Some(GuardaDeRascunhos::new(pasta.join("rascunhos.bin"), std::sync::Arc::new(cifra)))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// A cifra do macOS: AES-256-GCM com uma chave aleatória que mora fora do arquivo. A regra fica
/// aqui, sem o sistema, e os testes rodam em qualquer computador; o lugar de verdade da chave, as
/// Chaves, é `NasChaves`.
#[cfg(any(target_os = "macos", test))]
mod chave_guardada {
    use std::sync::Mutex;

    use awikabot_cliente::guarda_de_rascunhos::Cifra;
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
    use ring::rand::{SecureRandom, SystemRandom};

    /// O começo de todo arquivo cifrado assim, com a versão do formato.
    const MARCA: &[u8] = b"awikabot-rascunhos-1:";
    /// Autenticado junto com o texto, sem ir no arquivo: um cifrado de outro uso da mesma chave
    /// não passa por rascunho.
    const CONTEXTO: &[u8] = b"awikabot.desktop.rascunhos";
    const TAMANHO_DA_CHAVE: usize = 32;

    /// O lugar da chave não respondeu: não se sabe se há chave lá.
    #[derive(Debug)]
    pub struct ChaveIndisponivel;

    /// Onde a chave mora, fora do arquivo.
    pub trait LugarDaChave {
        /// A chave guardada, ou `None` se não há nenhuma.
        fn ler(&self) -> Result<Option<Vec<u8>>, ChaveIndisponivel>;
        fn gravar(&self, chave: &[u8]) -> Result<(), ChaveIndisponivel>;
    }

    pub struct CifraComChave<L> {
        lugar: L,
        /// A chave lida ou criada nesta abertura do app: o lugar só é consultado até achá-la.
        chave: Mutex<Option<LessSafeKey>>,
    }

    impl<L: LugarDaChave> CifraComChave<L> {
        pub fn new(lugar: L) -> Self {
            Self { lugar, chave: Mutex::new(None) }
        }

        /// Roda `usar` com a chave. Sem chave guardada, só a gravação (`criar`) faz uma nova.
        fn com_chave<T>(&self, criar: bool, usar: impl FnOnce(&LessSafeKey) -> Option<T>) -> Option<T> {
            let mut guardada = self.chave.lock().ok()?;
            if guardada.is_none() {
                *guardada = self.buscar(criar);
            }
            usar(guardada.as_ref()?)
        }

        fn buscar(&self, criar: bool) -> Option<LessSafeKey> {
            // O lugar que não respondeu não ganha chave nova: ela tomaria o lugar da que talvez
            // esteja lá, e o arquivo guardado não se decifraria mais.
            match self.lugar.ler().ok()? {
                Some(bytes) if bytes.len() == TAMANHO_DA_CHAVE => chave(&bytes),
                // Sem chave, ou com uma do tamanho errado, que não decifraria nada de qualquer jeito.
                _ if criar => {
                    let mut bytes = [0u8; TAMANHO_DA_CHAVE];
                    SystemRandom::new().fill(&mut bytes).ok()?;
                    self.lugar.gravar(&bytes).ok()?;
                    chave(&bytes)
                }
                _ => None,
            }
        }
    }

    fn chave(bytes: &[u8]) -> Option<LessSafeKey> {
        Some(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, bytes).ok()?))
    }

    /// O arquivo: a marca, o nonce, aleatório a cada gravação, e o texto cifrado com a etiqueta
    /// que o autentica.
    impl<L: LugarDaChave> Cifra for CifraComChave<L> {
        fn cifrar(&self, claro: &[u8]) -> Option<Vec<u8>> {
            self.com_chave(true, |chave| {
                let mut nonce = [0u8; NONCE_LEN];
                SystemRandom::new().fill(&mut nonce).ok()?;
                let mut corpo = claro.to_vec();
                chave.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(CONTEXTO), &mut corpo).ok()?;
                Some([MARCA, &nonce, &corpo].concat())
            })
        }

        fn decifrar(&self, cifrado: &[u8]) -> Option<Vec<u8>> {
            let (nonce, corpo) = cifrado.strip_prefix(MARCA)?.split_first_chunk::<NONCE_LEN>()?;
            let nonce = Nonce::assume_unique_for_key(*nonce);
            self.com_chave(false, |chave| {
                let mut corpo = corpo.to_vec();
                chave.open_in_place(nonce, Aad::from(CONTEXTO), &mut corpo).ok().map(|claro| claro.to_vec())
            })
        }
    }

    /// A chave nas Chaves da conta da pessoa, no serviço do app, ao lado da sessão.
    #[cfg(target_os = "macos")]
    pub struct NasChaves;

    #[cfg(target_os = "macos")]
    impl NasChaves {
        fn item() -> Result<keyring::Entry, ChaveIndisponivel> {
            keyring::Entry::new("awikabot", "rascunhos").map_err(|_| ChaveIndisponivel)
        }
    }

    #[cfg(target_os = "macos")]
    impl LugarDaChave for NasChaves {
        fn ler(&self) -> Result<Option<Vec<u8>>, ChaveIndisponivel> {
            match Self::item()?.get_secret() {
                Ok(chave) => Ok(Some(chave)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => Err(ChaveIndisponivel),
            }
        }

        fn gravar(&self, chave: &[u8]) -> Result<(), ChaveIndisponivel> {
            Self::item()?.set_secret(chave).map_err(|_| ChaveIndisponivel)
        }
    }

    #[cfg(test)]
    mod testes {
        use std::sync::{Arc, Mutex};

        use super::*;

        /// Um lugar de chave na memória, que os testes podem deixar sem resposta.
        #[derive(Clone, Default)]
        struct NaMemoria(Arc<Mutex<Estado>>);

        #[derive(Default)]
        struct Estado {
            chave: Option<Vec<u8>>,
            /// A leitura falha, e a gravação continua aceita: o caso em que uma chave nova
            /// tomaria o lugar da guardada.
            leitura_sem_resposta: bool,
            gravacao_recusada: bool,
            gravacoes: usize,
        }

        impl NaMemoria {
            fn estado(&self) -> std::sync::MutexGuard<'_, Estado> {
                self.0.lock().expect("estado")
            }
        }

        impl LugarDaChave for NaMemoria {
            fn ler(&self) -> Result<Option<Vec<u8>>, ChaveIndisponivel> {
                let estado = self.estado();
                if estado.leitura_sem_resposta {
                    return Err(ChaveIndisponivel);
                }
                Ok(estado.chave.clone())
            }

            fn gravar(&self, chave: &[u8]) -> Result<(), ChaveIndisponivel> {
                let mut estado = self.estado();
                if estado.gravacao_recusada {
                    return Err(ChaveIndisponivel);
                }
                estado.chave = Some(chave.to_vec());
                estado.gravacoes += 1;
                Ok(())
            }
        }

        const CLARO: &[u8] = "rascunho com acento e emoji 😀".as_bytes();

        /// Cifra `claro` com a chave `bytes` e o contexto dado, no formato do arquivo.
        fn cifrado_a_mao(bytes: &[u8], contexto: &[u8], claro: &[u8]) -> Vec<u8> {
            let nonce = [9u8; NONCE_LEN];
            let mut corpo = claro.to_vec();
            chave(bytes)
                .expect("chave")
                .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(contexto), &mut corpo)
                .expect("cifrar");
            [MARCA, &nonce, &corpo].concat()
        }

        #[test]
        fn a_abertura_seguinte_decifra_o_que_esta_cifrou_e_o_arquivo_nao_leva_o_texto() {
            let lugar = NaMemoria::default();
            let esta = CifraComChave::new(lugar.clone());
            let cifrado = esta.cifrar(CLARO).expect("cifrar");
            assert!(cifrado.starts_with(MARCA));
            assert!(!cifrado.windows(CLARO.len()).any(|trecho| trecho == CLARO), "o texto não aparece às claras");
            assert_ne!(esta.cifrar(CLARO).expect("cifrar de novo"), cifrado, "cada gravação tem o próprio nonce");

            let seguinte = CifraComChave::new(lugar.clone());
            assert_eq!(seguinte.decifrar(&cifrado).as_deref(), Some(CLARO));
            let estado = lugar.estado();
            assert_eq!(estado.gravacoes, 1, "uma chave só, criada na primeira gravação");
            assert_eq!(estado.chave.as_ref().map(Vec::len), Some(TAMANHO_DA_CHAVE));
        }

        #[test]
        fn sem_chave_guardada_a_leitura_nao_cria_e_a_gravacao_cria_uma_so() {
            let de_outro_lugar = CifraComChave::new(NaMemoria::default()).cifrar(CLARO).expect("cifrar");
            let lugar = NaMemoria::default();
            let cifra = CifraComChave::new(lugar.clone());
            assert_eq!(cifra.decifrar(&de_outro_lugar), None);
            assert_eq!(lugar.estado().gravacoes, 0, "ler não cria chave");

            cifra.cifrar(CLARO).expect("cifrar");
            cifra.cifrar(CLARO).expect("cifrar de novo");
            assert_eq!(lugar.estado().gravacoes, 1);
        }

        #[test]
        fn com_a_leitura_sem_resposta_nada_e_cifrado_e_a_chave_guardada_fica() {
            let lugar = NaMemoria::default();
            let cifrado = CifraComChave::new(lugar.clone()).cifrar(CLARO).expect("cifrar");
            let guardada = lugar.estado().chave.clone();

            // A gravação continua aceita: uma chave nova por cima da guardada perderia o arquivo.
            lugar.estado().leitura_sem_resposta = true;
            let cifra = CifraComChave::new(lugar.clone());
            assert_eq!(cifra.cifrar(CLARO), None, "sem a chave, o texto não vai ao disco");
            assert_eq!(cifra.decifrar(&cifrado), None);
            assert_eq!(lugar.estado().chave, guardada, "nenhuma chave nova por cima da guardada");
            assert_eq!(lugar.estado().gravacoes, 1);

            lugar.estado().leitura_sem_resposta = false;
            assert_eq!(cifra.decifrar(&cifrado).as_deref(), Some(CLARO), "quando a leitura volta, a chave é lida");
        }

        #[test]
        fn chave_nova_que_nao_se_grava_nao_cifra_nada() {
            let lugar = NaMemoria::default();
            lugar.estado().gravacao_recusada = true;
            let cifra = CifraComChave::new(lugar.clone());
            assert_eq!(cifra.cifrar(CLARO), None, "uma chave que não ficou guardada não decifraria o arquivo depois");
            assert_eq!(lugar.estado().chave, None);

            lugar.estado().gravacao_recusada = false;
            let cifrado = cifra.cifrar(CLARO).expect("cifrar quando a gravação volta");
            assert_eq!(CifraComChave::new(lugar.clone()).decifrar(&cifrado).as_deref(), Some(CLARO));
        }

        #[test]
        fn byte_trocado_arquivo_curto_outra_chave_ou_outro_contexto_nao_decifram() {
            let lugar = NaMemoria::default();
            let cifra = CifraComChave::new(lugar.clone());
            let cifrado = cifra.cifrar(CLARO).expect("cifrar");
            for posicao in 0..cifrado.len() {
                let mut trocado = cifrado.clone();
                trocado[posicao] ^= 0x01;
                assert_eq!(cifra.decifrar(&trocado), None, "byte {posicao} trocado");
            }
            for tamanho in [0, MARCA.len(), MARCA.len() + NONCE_LEN - 1, MARCA.len() + NONCE_LEN, cifrado.len() - 1] {
                assert_eq!(cifra.decifrar(&cifrado[..tamanho]), None, "só os primeiros {tamanho} bytes");
            }
            assert_eq!(CifraComChave::new(NaMemoria::default()).decifrar(&cifrado), None, "outra chave");

            let bytes = lugar.estado().chave.clone().expect("chave");
            assert_eq!(cifra.decifrar(&cifrado_a_mao(&bytes, CONTEXTO, CLARO)).as_deref(), Some(CLARO), "o formato, montado à mão");
            assert_eq!(cifra.decifrar(&cifrado_a_mao(&bytes, b"outro uso da chave", CLARO)), None, "outro contexto");
        }

        #[test]
        fn chave_do_tamanho_errado_nao_decifra_e_a_gravacao_poe_outra() {
            let lugar = NaMemoria::default();
            lugar.estado().chave = Some(vec![7; 16]);
            let cifra = CifraComChave::new(lugar.clone());
            assert_eq!(cifra.decifrar(&cifrado_a_mao(&[7; TAMANHO_DA_CHAVE], CONTEXTO, CLARO)), None);
            assert_eq!(lugar.estado().gravacoes, 0);

            let cifrado = cifra.cifrar(CLARO).expect("cifrar");
            let nova = lugar.estado().chave.clone().expect("chave nova");
            assert_eq!(nova.len(), TAMANHO_DA_CHAVE);
            assert_eq!(CifraComChave::new(lugar.clone()).decifrar(&cifrado).as_deref(), Some(CLARO));
        }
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
