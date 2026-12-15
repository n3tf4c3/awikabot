//! Receptor HTTP efêmero em `127.0.0.1` para concluir o fluxo OAuth 2.0 PKCE do Google sem
//! exigir que a pessoa copie o código da barra de endereços.
//!
//! Ouve em porta livre escolhida pelo sistema operacional, aceita um único retorno `GET` em
//! `/google/callback` com `state` idêntico ao emitido pelo servidor (comparação em tempo
//! constante), nunca reflete código nem estado na resposta HTML e encerra o socket assim que
//! recebe o retorno, expira ou é cancelado.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CAMINHO_CALLBACK: &str = "/google/callback";
const LIMITE_PEDIDO_BYTES: usize = 8 * 1024;
const LIMITE_CODIGO_BYTES: usize = 2048;

/// Resultado da espera pelo redirecionamento OAuth do navegador.
#[derive(Debug, PartialEq, Eq)]
pub enum RetornoOAuthLoopback {
    /// Código recebido com `state` validado.
    Codigo(String),
    /// A pessoa cancelou ou o provedor devolveu `error=...` com `state` válido.
    Recusado,
    /// O prazo expirou sem retorno válido.
    Expirado,
    /// O app cancelou a espera (tela fechada, cancelado ou desconectado).
    Cancelado,
}

/// Socket loopback efêmero aguardando um retorno OAuth.
pub struct ReceptorOAuthLoopback {
    escuta: TcpListener,
    porta: u16,
    cancelado: Arc<AtomicBool>,
}

impl ReceptorOAuthLoopback {
    /// Abre um socket exclusivamente em `127.0.0.1:0`.
    pub fn abrir() -> std::io::Result<Self> {
        let escuta = TcpListener::bind("127.0.0.1:0")?;
        let porta = escuta.local_addr()?.port();
        escuta.set_nonblocking(true)?;
        Ok(Self { escuta, porta, cancelado: Arc::new(AtomicBool::new(false)) })
    }

    /// Endereço `redirect_uri` exato para enviar em `POST /v1/integracoes/google/oauth/iniciar`.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CAMINHO_CALLBACK}", self.porta)
    }

    /// Sinalizador para encerrar a espera imediatamente a partir da thread da interface.
    pub fn cancelador(&self) -> Arc<AtomicBool> {
        self.cancelado.clone()
    }

    /// Aguarda um único retorno válido até `prazo` ou cancelamento, fechando o socket ao terminar.
    pub fn esperar(self, estado_esperado: &str, prazo: Duration) -> RetornoOAuthLoopback {
        let limite = Instant::now() + prazo;
        loop {
            if self.cancelado.load(Ordering::Relaxed) {
                return RetornoOAuthLoopback::Cancelado;
            }
            if Instant::now() >= limite {
                return RetornoOAuthLoopback::Expirado;
            }
            match self.escuta.accept() {
                Ok((mut conexao, _)) => {
                    if let Some(resultado) = tratar_conexao(&mut conexao, estado_esperado) {
                        return resultado;
                    }
                }
                Err(erro) if erro.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(30));
                }
                Err(_) => return RetornoOAuthLoopback::Cancelado,
            }
        }
    }
}

fn tratar_conexao(conexao: &mut TcpStream, estado_esperado: &str) -> Option<RetornoOAuthLoopback> {
    let _ = conexao.set_nonblocking(false);
    let _ = conexao.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = conexao.set_write_timeout(Some(Duration::from_secs(2)));

    let mut buffer = [0u8; LIMITE_PEDIDO_BYTES];
    let lidos = match conexao.read(&mut buffer) {
        Ok(n) if n > 0 => n,
        _ => return None,
    };
    let texto = std::str::from_utf8(&buffer[..lidos]).ok()?;
    let primeira_linha = texto.lines().next()?;
    let mut partes = primeira_linha.split_whitespace();
    let metodo = partes.next()?;
    let alvo = partes.next()?;

    if metodo != "GET" {
        responder_html(conexao, "405 Method Not Allowed", "Método não permitido.");
        return None;
    }

    let (caminho, query) = match alvo.split_once('?') {
        Some((c, q)) => (c, q),
        None => (alvo, ""),
    };
    if caminho != CAMINHO_CALLBACK {
        responder_html(conexao, "404 Not Found", "Caminho não encontrado.");
        return None;
    }

    let mut codigo: Option<String> = None;
    let mut estado: Option<String> = None;
    let mut erro_oauth = false;
    for par in query.split('&').filter(|p| !p.is_empty()) {
        let (chave, valor) = par.split_once('=').unwrap_or((par, ""));
        match chave {
            "code" => codigo = decodificar_query(valor),
            "state" => estado = decodificar_query(valor),
            "error" if !valor.is_empty() => erro_oauth = true,
            _ => {}
        }
    }

    let estado_recebido = estado.as_deref().unwrap_or("");
    if !igual_em_tempo_constante(estado_recebido.as_bytes(), estado_esperado.as_bytes()) {
        responder_html(conexao, "400 Bad Request", "Estado de autorização inválido. Tente iniciar novamente no awikabot.");
        return None;
    }

    if erro_oauth {
        responder_html(conexao, "200 OK", "Autorização cancelada. Pode fechar esta aba e voltar ao awikabot.");
        return Some(RetornoOAuthLoopback::Recusado);
    }

    let Some(codigo) = codigo
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty() && c.len() <= LIMITE_CODIGO_BYTES && !c.bytes().any(|b| b < 0x20 || b == 0x7f))
    else {
        responder_html(conexao, "400 Bad Request", "Código de autorização ausente ou inválido.");
        return None;
    };

    responder_html(conexao, "200 OK", "Autorização recebida. Pode fechar esta aba e voltar ao awikabot.");
    Some(RetornoOAuthLoopback::Codigo(codigo))
}

fn responder_html(conexao: &mut TcpStream, status: &str, mensagem: &str) {
    let corpo =
        format!("<!doctype html><html lang=\"pt-BR\"><meta charset=\"utf-8\"><title>awikabot</title><body><p>{mensagem}</p></body></html>");
    let resposta = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\n\r\n{corpo}",
        corpo.len()
    );
    let _ = conexao.write_all(resposta.as_bytes());
    let _ = conexao.flush();
}

fn igual_em_tempo_constante(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn decodificar_query(bruto: &str) -> Option<String> {
    let bytes = bruto.as_bytes();
    let mut saida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                saida.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = hex(bytes[i + 1])?;
                let lo = hex(bytes[i + 2])?;
                saida.push((hi << 4) | lo);
                i += 3;
            }
            b'%' => return None,
            b => {
                saida.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(saida).ok()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pedir_raw(url: &str, caminho_e_query: &str) -> String {
        let endereco = url.strip_prefix("http://").unwrap().split('/').next().unwrap();
        let mut s = TcpStream::connect(endereco).expect("conectar loopback");
        let req = format!("GET {caminho_e_query} HTTP/1.1\r\nHost: {endereco}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).expect("enviar");
        let mut resp = String::new();
        s.read_to_string(&mut resp).expect("ler");
        resp
    }

    #[test]
    fn recebe_codigo_ignora_favicon_e_rejeita_estado_divergente_sem_refletir_segredo() {
        let receptor = ReceptorOAuthLoopback::abrir().expect("abrir loopback");
        let redirect = receptor.redirect_uri();
        assert!(redirect.starts_with("http://127.0.0.1:"));
        assert!(redirect.ends_with("/google/callback"));

        let espera = std::thread::spawn(move || receptor.esperar("estado-esperado-123", Duration::from_secs(5)));

        let r_fav = pedir_raw(&redirect, "/favicon.ico");
        assert!(r_fav.starts_with("HTTP/1.1 404"));

        let r_errado = pedir_raw(&redirect, "/google/callback?code=codigo-errado&state=outro-estado");
        assert!(r_errado.starts_with("HTTP/1.1 400"));
        assert!(!r_errado.contains("codigo-errado"));

        let r_ok = pedir_raw(&redirect, "/google/callback?code=4%2Fcodigo-ok&state=estado-esperado-123");
        assert!(r_ok.starts_with("HTTP/1.1 200 OK"));
        assert!(r_ok.contains("Cache-Control: no-store"));
        assert!(r_ok.contains("Content-Security-Policy: default-src 'none'"));
        assert!(!r_ok.contains("codigo-ok"));
        assert!(!r_ok.contains("estado-esperado-123"));

        assert_eq!(espera.join().unwrap(), RetornoOAuthLoopback::Codigo("4/codigo-ok".into()));
    }

    #[test]
    fn trata_recusa_do_usuario_e_cancelamento_pelo_app() {
        let receptor = ReceptorOAuthLoopback::abrir().expect("abrir");
        let redirect = receptor.redirect_uri();
        let espera = std::thread::spawn(move || receptor.esperar("est-1", Duration::from_secs(5)));
        let resp = pedir_raw(&redirect, "/google/callback?error=access_denied&state=est-1");
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(espera.join().unwrap(), RetornoOAuthLoopback::Recusado);

        let receptor2 = ReceptorOAuthLoopback::abrir().expect("abrir 2");
        let cancelador = receptor2.cancelador();
        let espera2 = std::thread::spawn(move || receptor2.esperar("est-2", Duration::from_secs(5)));
        cancelador.store(true, Ordering::Relaxed);
        assert_eq!(espera2.join().unwrap(), RetornoOAuthLoopback::Cancelado);
    }
}
