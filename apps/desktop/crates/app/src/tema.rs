//! Cores e medidas da interface. É o único módulo com cor literal.
//!
//! O tema escuro repete os valores do tema escuro do termIAX, para os dois apps terem a mesma
//! cara. Só os valores vêm de lá; nenhum código. O termIAX não tem tema claro próprio, então os
//! valores do claro são daqui, com os mesmos papéis e o contraste conferido em teste.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Rgba, WindowAppearance, rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tema {
    Escuro,
    Claro,
}

struct Paleta {
    fundo: u32,
    painel: u32,
    elevado: u32,
    sob_o_mouse: u32,
    selecionado: u32,
    divisoria: u32,
    borda_de_controle: u32,
    texto: u32,
    texto_forte: u32,
    texto_secundario: u32,
    texto_apagado: u32,
    destaque: u32,
    texto_no_destaque: u32,
    selecao_de_texto: u32,
    estado_ok: u32,
    estado_de_aviso: u32,
    estado_de_erro: u32,
    /// A cor do capacete de cada bot, na ordem de `awikabot_cliente::cor_do_bot`: menta,
    /// coral, âmbar, lavanda, céu e rosa.
    bots: [u32; CORES_DE_BOT],
}

const CORES_DE_BOT: usize = awikabot_cliente::cor_do_bot::CORES;

/// Olhos e visor dos mascotes mantêm as cores nos dois temas.
const OLHO: u32 = 0xFFFFFF;
const PUPILA: u32 = 0x0C1931;

const ESCURA: Paleta = Paleta {
    fundo: 0x1E1E1E,
    painel: 0x212121,
    elevado: 0x262626,
    sob_o_mouse: 0x2A2A2A,
    selecionado: 0x373737,
    divisoria: 0x303030,
    borda_de_controle: 0x3A3A3A,
    texto: 0xD8D8D8,
    texto_forte: 0xF0F0F0,
    texto_secundario: 0x9A9A9A,
    texto_apagado: 0x6E6E6E,
    destaque: 0x5AA0F2,
    texto_no_destaque: 0x111418,
    selecao_de_texto: 0x38516D,
    estado_ok: 0x69C27E,
    estado_de_aviso: 0xE9B452,
    estado_de_erro: 0xF47B74,
    bots: [0x4FD1A5, 0xFF8A7A, 0xF5C044, 0xB59CFF, 0x5CC0FF, 0xFF7AC0],
};

const CLARA: Paleta = Paleta {
    fundo: 0xFBFCFF,
    painel: 0xF1F4F9,
    elevado: 0xFFFFFF,
    sob_o_mouse: 0xE8EDF5,
    selecionado: 0xDEE6F3,
    divisoria: 0xDDE4EF,
    borda_de_controle: 0xC7D1E0,
    texto: 0x27334B,
    texto_forte: 0x142139,
    texto_secundario: 0x52637A,
    texto_apagado: 0x65728A,
    destaque: 0x295FD3,
    texto_no_destaque: 0xFFFFFF,
    selecao_de_texto: 0xC7DBF3,
    estado_ok: 0x2F7D32,
    estado_de_aviso: 0x8A6A00,
    estado_de_erro: 0xC5352C,
    bots: [0x13896A, 0xD9472F, 0x9A6A00, 0x7454E8, 0x1A7FD1, 0xD23C86],
};

/// O tema em uso. Vale para o processo inteiro: o app tem uma janela só.
static CLARO: AtomicBool = AtomicBool::new(false);

pub fn usar(tema: Tema) {
    CLARO.store(tema == Tema::Claro, Ordering::Relaxed);
}

pub fn atual() -> Tema {
    if CLARO.load(Ordering::Relaxed) { Tema::Claro } else { Tema::Escuro }
}

/// O tema que acompanha a aparência que o sistema deu à janela.
pub fn da_aparencia(aparencia: WindowAppearance) -> Tema {
    match aparencia {
        WindowAppearance::Light | WindowAppearance::VibrantLight => Tema::Claro,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Tema::Escuro,
    }
}

/// Em build de desenvolvimento, `AWIKA_TEMA=claro` ou `escuro` fixa o tema, para a prova visual
/// capturar os dois sem mexer na configuração do sistema. O build de release ignora a variável.
pub fn fixado_para_a_prova() -> Option<Tema> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("AWIKA_TEMA").ok()?.as_str() {
        "claro" => Some(Tema::Claro),
        "escuro" => Some(Tema::Escuro),
        _ => None,
    }
}

fn paleta_de(tema: Tema) -> &'static Paleta {
    match tema {
        Tema::Escuro => &ESCURA,
        Tema::Claro => &CLARA,
    }
}

fn paleta() -> &'static Paleta {
    paleta_de(atual())
}

/// Fundo da janela e da área central.
pub fn fundo() -> Rgba {
    rgb(paleta().fundo)
}

/// Painel lateral.
pub fn painel() -> Rgba {
    rgb(paleta().painel)
}

/// Campos, cartões e botões secundários.
pub fn elevado() -> Rgba {
    rgb(paleta().elevado)
}

pub fn sob_o_mouse() -> Rgba {
    rgb(paleta().sob_o_mouse)
}

pub fn selecionado() -> Rgba {
    rgb(paleta().selecionado)
}

pub fn divisoria() -> Rgba {
    rgb(paleta().divisoria)
}

pub fn borda_de_controle() -> Rgba {
    rgb(paleta().borda_de_controle)
}

pub fn texto() -> Rgba {
    rgb(paleta().texto)
}

pub fn texto_forte() -> Rgba {
    rgb(paleta().texto_forte)
}

pub fn texto_secundario() -> Rgba {
    rgb(paleta().texto_secundario)
}

/// Dicas dentro de campos vazios.
pub fn texto_apagado() -> Rgba {
    rgb(paleta().texto_apagado)
}

/// Botão principal, foco e cursor.
pub fn destaque() -> Rgba {
    rgb(paleta().destaque)
}

pub fn texto_no_destaque() -> Rgba {
    rgb(paleta().texto_no_destaque)
}

/// Fundo do texto selecionado num campo.
pub fn selecao_de_texto() -> Rgba {
    rgb(paleta().selecao_de_texto)
}

pub fn estado_ok() -> Rgba {
    rgb(paleta().estado_ok)
}

pub fn estado_de_aviso() -> Rgba {
    rgb(paleta().estado_de_aviso)
}

pub fn estado_de_erro() -> Rgba {
    rgb(paleta().estado_de_erro)
}

/// O azul do guia e a faísca na ponta da antena são os mesmos nos dois temas.
pub fn casco_do_guia() -> Rgba {
    rgb(0x3665EF)
}
pub fn luz_do_guia() -> Rgba {
    rgb(0x56E4FF)
}
pub fn faisca() -> Rgba {
    rgb(0xFFB936)
}

/// O corpo do bot. `indice` vem de `awikabot_cliente::cor_do_bot`.
pub fn cor_de_bot(indice: usize) -> Rgba {
    rgb(paleta().bots[indice % CORES_DE_BOT])
}

impl Paleta {
    fn superficie_do_bot(&self, cor: Rgba) -> Rgba {
        rgb(self.painel).blend(cor.opacity(0.12))
    }

    fn fundo_da_pergunta(&self) -> Rgba {
        rgb(self.fundo).blend(rgb(self.destaque).opacity(0.16))
    }

    fn legenda(&self, fundo: Rgba) -> Rgba {
        fundo.blend(rgb(self.texto_forte).opacity(0.76))
    }
}

/// A mesma tinta identifica o bot na lateral e no início do cabeçalho.
pub fn superficie_do_bot(cor: Rgba) -> Rgba {
    paleta().superficie_do_bot(cor)
}

pub fn cartao_do_bot(cor: Rgba) -> Rgba {
    tinta_do_cartao(atual(), cor)
}

fn tinta_do_cartao(tema: Tema, cor: Rgba) -> Rgba {
    rgb(paleta_de(tema).elevado).blend(cor.opacity(if tema == Tema::Escuro { 0.18 } else { 0.1 }))
}

pub fn fundo_da_pergunta() -> Rgba {
    paleta().fundo_da_pergunta()
}

/// Texto pequeno precisa de mais contraste que o desenho do bot.
pub fn legenda(fundo: Rgba) -> Rgba {
    paleta().legenda(fundo)
}

pub fn olho() -> Rgba {
    rgb(OLHO)
}

pub fn pupila() -> Rgba {
    rgb(PUPILA)
}

/// Texto da interface, em pixels.
pub const TAMANHO_DO_TEXTO: f32 = 13.0;
/// Rótulos pequenos e a linha de estado.
pub const TAMANHO_PEQUENO: f32 = 11.5;
/// Altura de linha da interface: 1,35 vezes o texto.
pub const ALTURA_DA_LINHA: f32 = 18.0;

#[cfg(test)]
mod testes {
    use super::*;

    /// Luminância relativa de uma cor, pela fórmula do WCAG.
    fn luminancia(cor: u32) -> f64 {
        let canal = |deslocamento: u32| {
            let valor = f64::from((cor >> deslocamento) & 0xFF) / 255.0;
            if valor <= 0.04045 { valor / 12.92 } else { ((valor + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * canal(16) + 0.7152 * canal(8) + 0.0722 * canal(0)
    }

    fn contraste(a: u32, b: u32) -> f64 {
        let (clara, escura) = if luminancia(a) > luminancia(b) { (a, b) } else { (b, a) };
        (luminancia(clara) + 0.05) / (luminancia(escura) + 0.05)
    }

    #[test]
    fn o_texto_e_legivel_sobre_cada_fundo_nos_dois_temas() {
        for (nome, paleta) in [("escuro", &ESCURA), ("claro", &CLARA)] {
            let fundos = [("fundo", paleta.fundo), ("painel", paleta.painel), ("elevado", paleta.elevado)];
            let textos = [
                ("texto", paleta.texto),
                ("texto forte", paleta.texto_forte),
                ("texto secundário", paleta.texto_secundario),
                ("estado ok", paleta.estado_ok),
                ("estado de aviso", paleta.estado_de_aviso),
                ("estado de erro", paleta.estado_de_erro),
            ];
            for (do_fundo, fundo) in fundos {
                for (do_texto, texto) in textos {
                    let medido = contraste(texto, fundo);
                    assert!(medido >= 4.5, "tema {nome}: {do_texto} sobre {do_fundo} tem contraste {medido:.2}");
                }
            }
            // Os pares fixos: a linha selecionada, o botão principal, o texto selecionado num campo.
            let pares = [
                ("texto forte sobre a linha selecionada", paleta.texto_forte, paleta.selecionado),
                ("texto sobre a linha sob o mouse", paleta.texto, paleta.sob_o_mouse),
                ("texto do botão principal", paleta.texto_no_destaque, paleta.destaque),
                ("texto selecionado num campo", paleta.texto, paleta.selecao_de_texto),
            ];
            for (o_que, texto, fundo) in pares {
                let medido = contraste(texto, fundo);
                assert!(medido >= 4.5, "tema {nome}: {o_que} tem contraste {medido:.2}");
            }
            // O cursor e a borda de foco só precisam se destacar do campo.
            assert!(contraste(paleta.destaque, paleta.elevado) >= 3.0, "tema {nome}: destaque sobre o campo");
        }
    }

    #[test]
    fn os_textos_contrastam_com_a_tinta_da_conversa_da_lateral_e_do_kanban() {
        for tema in [Tema::Escuro, Tema::Claro] {
            let paleta = paleta_de(tema);
            let forte = rgb(paleta.texto_forte);
            let pergunta = paleta.fundo_da_pergunta();
            for cor in paleta.bots {
                let faixa = paleta.superficie_do_bot(rgb(cor));
                let rgb24 = |cor: Rgba| u32::from(cor) >> 8;
                assert!(contraste(cor, rgb24(faixa)) >= 3.);
                let cartao = tinta_do_cartao(tema, rgb(cor));
                for fundo in [pergunta, faixa, cartao, cartao.blend(rgb(cor).opacity(0.09))] {
                    for texto in [forte, paleta.legenda(fundo)] {
                        assert!(contraste(rgb24(texto), rgb24(fundo)) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn os_bots_se_destacam_de_onde_aparecem_e_os_olhos_do_corpo() {
        for (nome, paleta) in [("escuro", &ESCURA), ("claro", &CLARA)] {
            let fundos = [
                ("fundo", paleta.fundo),
                ("painel", paleta.painel),
                ("linha selecionada", paleta.selecionado),
                ("linha sob o mouse", paleta.sob_o_mouse),
            ];
            for (indice, corpo) in paleta.bots.iter().copied().enumerate() {
                // Um desenho, não texto: o mínimo é o de um ícone, 3:1.
                for (do_fundo, fundo) in fundos {
                    let medido = contraste(corpo, fundo);
                    assert!(medido >= 3.0, "tema {nome}: cor de bot {indice} sobre {do_fundo} tem contraste {medido:.2}");
                }
                // A pupila se vê em contraste com o olho; o branco também distingue os reflexos sobre a carcaça.
                assert!(contraste(OLHO, corpo) >= 1.4, "tema {nome}: olho sobre a cor de bot {indice}");
            }
            assert!(contraste(PUPILA, OLHO) >= 4.5, "tema {nome}: pupila sobre o olho");
            let mut unicas = paleta.bots.to_vec();
            unicas.sort_unstable();
            unicas.dedup();
            assert_eq!(unicas.len(), CORES_DE_BOT, "tema {nome}: duas cores de bot iguais");
            // Nenhum bot usa o azul do orquestrador, que é o destaque.
            assert!(!paleta.bots.contains(&paleta.destaque), "tema {nome}: um bot com a cor do orquestrador");
        }
    }

    #[test]
    fn o_tema_acompanha_a_aparencia_da_janela() {
        assert_eq!(da_aparencia(WindowAppearance::Light), Tema::Claro);
        assert_eq!(da_aparencia(WindowAppearance::VibrantLight), Tema::Claro);
        assert_eq!(da_aparencia(WindowAppearance::Dark), Tema::Escuro);
        assert_eq!(da_aparencia(WindowAppearance::VibrantDark), Tema::Escuro);
    }
}
