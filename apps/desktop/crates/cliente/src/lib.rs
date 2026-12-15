//! Cliente do servidor do awikabot, sem interface.
//!
//! O contrato (`contrato`) é gerado de `packages/core` e não se edita à mão. O resto segue as
//! mesmas regras do cliente do app de celular, em `apps/mobile/src/lib`.

#[rustfmt::skip]
pub mod contrato;

pub mod api;
pub mod aprovacoes;
pub mod atualizacao;
pub mod canal;
pub mod catalogo;
pub mod chave_do_motor;
pub mod conversa;
pub mod cor_do_bot;
pub mod despareamento;
pub mod endereco;
pub mod expo;
pub mod fluxo;
pub mod formulario_bot;
pub mod formulario_tarefa;
pub mod gasto;
pub mod google;
pub mod guarda_de_rascunhos;
pub mod lista_de_bots;
pub mod lista_viva;
pub mod motores;
pub mod oauth_loopback;
pub(crate) mod opcional_nulo;
pub mod pendencias;
pub mod preferencias;
pub mod profissao;
pub mod quadro;
pub mod rascunho;
pub mod recarga;
pub mod rotinas;
#[cfg(feature = "teste-suporte")]
pub mod servidor_de_teste;
pub mod sessao;
pub mod sse;
