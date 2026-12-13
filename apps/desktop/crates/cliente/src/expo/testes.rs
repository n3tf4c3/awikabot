use super::*;
use crate::{
    contrato::Dispositivo,
    sessao::{self, CofreEmMemoria},
};
use std::io::{Read, Write};
const BOT: &str = "aaaaaaaaaaaaaaaa";
const REVISOR: &str = "bbbbbbbbbbbbbbbb";
const PROJETO: &str = "12345678-aaaa-bbbb-cccc-123456789abc";
const SEGREDO: &str = "valor-ficticio-do-teste";

#[test]
fn duas_reservas_concorrentes_so_uma_sai() {
    let (cofre, dono, a) = preparar();
    let b = Cartao::abrir(&cofre, &dono, BOT).unwrap();
    let partida = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let reservar = |mut cartao: Cartao| {
            partida.wait();
            let op = cartao.autorizar(&cofre, BOT, Permissao::UmaVez);
            op.is_ok()
        };
        let outro = scope.spawn(move || reservar(b));
        assert_ne!(reservar(a), outro.join().unwrap());
    });
    assert_eq!(Cartao::abrir(&cofre, &dono, BOT).unwrap().usos(), 1);
}

#[test]
fn http_so_le_o_estado_e_recusa_redirecionamento() {
    for status in [200, 307, 401, 403] {
        let (cofre, _, mut a) = preparar();
        let op = a.autorizar(&cofre, BOT, Permissao::UmaVez).unwrap();
        let servidor = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/graphql", servidor.local_addr().unwrap());
        let destino = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        destino.set_nonblocking(true).unwrap();
        let redirecionamento = destino.local_addr().unwrap();
        let teste = std::thread::spawn(move || {
            let (mut fluxo, _) = servidor.accept().unwrap();
            fluxo.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
            let mut pedido = Vec::new();
            let mut buf = [0; 1024];
            loop {
                let n = fluxo.read(&mut buf).unwrap();
                assert!(n > 0 && pedido.len() < 8192);
                pedido.extend_from_slice(&buf[..n]);
                if let Some((cabecalho, json)) = std::str::from_utf8(&pedido).unwrap().split_once("\r\n\r\n")
                    && let Ok(v) = serde_json::from_str::<serde_json::Value>(json)
                {
                    assert!(cabecalho.starts_with("POST /graphql HTTP/1.1"));
                    assert!(cabecalho.lines().any(|l| l.eq_ignore_ascii_case(&format!("authorization: Bearer {SEGREDO}"))));
                    assert_eq!(v, serde_json::json!({"query":CONSULTA,"variables":{"id":PROJETO}}));
                    break;
                }
            }
            let resposta = corpo("FINISHED");
            write!(
                fluxo,
                "HTTP/1.1 {status} Test\r\nLocation: http://{redirecionamento}/outro\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                resposta.len()
            )
            .unwrap();
            fluxo.write_all(&resposta).unwrap();
        });
        let resultado = op.com_transporte(&cofre, |c| requisicao(c, &url));
        teste.join().unwrap();
        assert_eq!(
            resultado,
            match status {
                200 => Ok(Estado::Concluida),
                401 | 403 => Err(Erro::Provedor),
                _ => Err(Erro::Indisponivel),
            }
        );
        assert_eq!(destino.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }
}

fn preparar() -> (CofreEmMemoria, Credencial, Cartao) {
    let sessao = Sessao {
        servidor: "https://exemplo.com".into(),
        token: "aparelho".into(),
        dispositivo: Dispositivo { id: BOT.into(), nome: "Teste".into(), criado_em: 1 },
    };
    let cofre = CofreEmMemoria::com(&sessao::serializar(&sessao));
    let dono = sessao.credencial();
    let mut cartao = Cartao::abrir(&cofre, &dono, BOT).unwrap();
    cartao.conectar(&cofre, PROJETO, SEGREDO).unwrap();
    (cofre, dono, cartao)
}

fn corpo(status: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"data":{"app":{"byId":{"id":PROJETO,"builds":[{"status":status,"log":SEGREDO}]}}}})).unwrap()
}

#[test]
fn reserva_unica_e_resultado_fechado() {
    let (cofre, dono, mut a) = preparar();
    let mut rival = Cartao::abrir(&cofre, &dono, BOT).unwrap();
    let consulta = a.autorizar(&cofre, BOT, Permissao::UmaVez).unwrap();
    assert!(a.autorizar(&cofre, BOT, Permissao::UmaVez).is_err());
    assert!(rival.autorizar(&cofre, BOT, Permissao::UmaVez).is_err());
    let estado = consulta
        .com_transporte(&cofre, |c| {
            assert_eq!(c.projeto, PROJETO);
            assert!(c.token == SEGREDO);
            Ok(corpo("FINISHED"))
        })
        .unwrap();
    assert_eq!(estado, Estado::Concluida);
    assert!(!estado.mensagem().contains(SEGREDO));
    let mut nova = Cartao::abrir(&cofre, &dono, BOT).unwrap();
    assert_eq!(nova.usos(), 1);
    assert!(nova.autorizar(&cofre, BOT, Permissao::Repetir).is_err());
    let sessao = sessao::carregar(&cofre).unwrap();
    assert_eq!(sessao.credencial(), dono);
    assert!(!sessao::serializar(&sessao).contains(SEGREDO));
}

#[test]
fn recorrencia_so_para_o_mesmo_bot_e_sessao() {
    let (cofre, dono, mut a) = preparar();
    assert!(a.autorizar(&cofre, REVISOR, Permissao::UmaVez).is_err());
    let operacao = a.autorizar(&cofre, BOT, Permissao::AteRevogar).unwrap();
    assert_eq!(operacao.com_transporte(&cofre, |_| Err(Erro::Indisponivel)), Err(Erro::Indisponivel));
    assert!(a.autorizar(&cofre, BOT, Permissao::Repetir).is_err());
    let mut outro = Cartao::abrir(&cofre, &dono, REVISOR).unwrap();
    for modo in [Permissao::UmaVez, Permissao::AteRevogar, Permissao::Repetir] {
        assert!(outro.autorizar(&cofre, REVISOR, modo).is_err())
    }
    let mut nova = Cartao::abrir(&cofre, &dono, BOT).unwrap();
    assert!(nova.recorrente());
    let op = nova.autorizar(&cofre, BOT, Permissao::Repetir).unwrap();
    let intruso = Credencial { token: "outra".into(), ..dono };
    assert!(Cartao::abrir(&cofre, &intruso, BOT).is_err());
    sessao::esquecer(&cofre).unwrap();
    assert!(op.com_transporte(&cofre, |_| panic!("despareado")).is_err());
    assert_eq!(cofre.valor(), None);
}

#[test]
fn revogar_antes_e_durante_a_consulta() {
    for durante in [false, true] {
        let (cofre, dono, mut a) = preparar();
        let op = a.autorizar(&cofre, BOT, Permissao::AteRevogar).unwrap();
        if !durante {
            a.desconectar(&cofre).unwrap()
        }
        let mut chamou = false;
        let resultado = op.com_transporte(&cofre, |_| {
            chamou = true;
            a.desconectar(&cofre).unwrap();
            Ok(corpo("FINISHED"))
        });
        assert_eq!(chamou, durante);
        assert_eq!(resultado, Err(Erro::Negado));
        assert!(!cofre.valor().unwrap().contains(SEGREDO));
        assert_eq!(sessao::carregar(&cofre).unwrap().credencial(), dono);
        a.conectar(&cofre, PROJETO, "outra-conexao").unwrap();
        assert!(!a.recorrente());
    }
}

#[test]
fn projeto_vazio_e_recusa_graphql_sao_resultados_distintos() {
    let vazio = serde_json::json!({"data":{"app":{"byId":{"id":PROJETO,"builds":[]}}}});
    let erro = serde_json::json!({"message":SEGREDO,"extensions":{"errorCode":"UNAUTHORIZED_ERROR"}});
    let recusa = serde_json::json!({"data":{"app":{"byId":null}},"errors":[erro]});
    let ler = |v: &serde_json::Value| interpretar(&serde_json::to_vec(v).unwrap(), PROJETO);
    assert_eq!(ler(&vazio), Ok(Estado::Nenhuma));
    assert_eq!(ler(&recusa), Err(Erro::Provedor));
    assert!(!ler(&recusa).unwrap_err().aviso().contains(SEGREDO));

    // Um erro parcial, texto livre ou um código de outra natureza não identifica uma recusa de acesso.
    let mut parcial = vazio;
    parcial["errors"] = recusa["errors"].clone();
    assert_eq!(ler(&parcial), Err(Erro::Indisponivel));
    for erros in [
        serde_json::json!([{"message":"UNAUTHORIZED_ERROR"}]),
        serde_json::json!([{"extensions":{"errorCode":SEGREDO}}]),
        serde_json::json!([erro, {"message":SEGREDO}]),
        serde_json::json!([]),
    ] {
        assert_eq!(ler(&serde_json::json!({"errors":erros})), Err(Erro::Indisponivel));
    }
}

#[test]
fn projeta_somente_estados_documentados() {
    assert_eq!(interpretar(&corpo("IN_PROGRESS"), PROJETO), Ok(Estado::Rodando));
    assert_eq!(interpretar(&corpo("FINISHED"), "outro"), Err(Erro::Indisponivel));
    let mut parcial: serde_json::Value = serde_json::from_slice(&corpo("FINISHED")).unwrap();
    parcial["errors"] = serde_json::json!([{"message":SEGREDO}]);
    for v in [serde_json::to_vec(&parcial).unwrap(), corpo(SEGREDO), SEGREDO.as_bytes().to_vec()] {
        let e = interpretar(&v, PROJETO).unwrap_err();
        assert!(!e.aviso().contains(SEGREDO));
    }
}

#[test]
fn recusa_antes_da_rede() {
    let (cofre, _, mut a) = preparar();
    cofre.falhar_ao_gravar(true);
    assert!(a.autorizar(&cofre, BOT, Permissao::UmaVez).is_err());
    cofre.falhar_ao_gravar(false);
    let op = a.autorizar(&cofre, BOT, Permissao::UmaVez).unwrap();
    drop(a);
    assert!(op.com_transporte(&cofre, |_| panic!("cartão fechado")).is_err());
}

#[test]
fn troca_de_token_invalida_reserva_mesmo_com_mesmo_projeto() {
    let (cofre, dono, mut a) = preparar();
    let op = a.autorizar(&cofre, BOT, Permissao::UmaVez).unwrap();
    let mut item = Item::ler(&cofre, &dono).unwrap();
    item.expo.as_mut().unwrap().token = "outro".into();
    item.gravar(&cofre).unwrap();
    assert!(op.com_transporte(&cofre, |_| panic!("uma autorização antiga chegou à conexão nova")).is_err());
}

#[test]
fn campo_invalido_e_expiracao() {
    let (cofre, _, mut a) = preparar();
    a.desconectar(&cofre).unwrap();
    assert_eq!(a.conectar(&cofre, "https://exemplo.com", SEGREDO), Err(Erro::Projeto));
    assert_eq!(a.conectar(&cofre, PROJETO, "texto\nextra"), Err(Erro::Token));
    a.abertura -= PRAZO;
    assert_eq!(a.conectar(&cofre, PROJETO, SEGREDO), Err(Erro::Expirou));
    assert!(a.autorizar(&cofre, BOT, Permissao::UmaVez).is_err());
}
