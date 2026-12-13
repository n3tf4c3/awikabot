//! Ícones vetoriais, retratos e a animação de resposta do desktop.

mod mascotes;
pub use mascotes::{avatar, orquestrador, retrato};

use std::f32::consts::PI;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, Bounds, Canvas, ContentMask, IntoElement, ParentElement, PathBuilder, Pixels, Point, Rgba, Styled,
    Window, canvas, div, point, px, size,
};

use crate::tema;

/// Para onde o robô olha, que é como ele mostra o que o bot está fazendo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Olhar {
    /// Parado: ao centro, um pouco para baixo.
    Parado,
    /// Respondendo: para a frente, para o texto que vem.
    Frente,
    /// Aguardando aprovação: para cima, para a pessoa.
    Cima,
    /// A resposta falhou: olhos em xis.
    Xis,
    /// A resposta foi parada: olhos fechados.
    Fechados,
}

/// Leva um ponto da grade de uma figura para a tela.
struct Grade {
    origem: Point<Pixels>,
    escala: f32,
    topo: f32,
}

impl Grade {
    fn de(bounds: Bounds<Pixels>, largura_da_grade: f32, topo: f32) -> Self {
        Self { origem: bounds.origin, escala: f32::from(bounds.size.width) / largura_da_grade, topo }
    }

    fn p(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.origem.x + px(x * self.escala), self.origem.y + px((y - self.topo) * self.escala))
    }

    fn medida(&self, valor: f32) -> Pixels {
        px(valor * self.escala)
    }
}

fn pintar(window: &mut Window, construtor: PathBuilder, cor: impl Into<gpui::Background>) {
    if let Ok(caminho) = construtor.build() {
        window.paint_path(caminho, cor);
    }
}

/// Uma elipse cheia, em dois meios arcos.
fn elipse(window: &mut Window, centro: Point<Pixels>, raios: Point<Pixels>, cor: Rgba) {
    let mut construtor = PathBuilder::fill();
    let direita = point(centro.x + raios.x, centro.y);
    construtor.move_to(direita);
    construtor.arc_to(raios, px(0.), false, true, point(centro.x - raios.x, centro.y));
    construtor.arc_to(raios, px(0.), false, true, direita);
    construtor.close();
    pintar(window, construtor, cor);
}

fn traco(window: &mut Window, largura: Pixels, pontos: &[Point<Pixels>], cor: Rgba) {
    let Some((primeiro, resto)) = pontos.split_first() else { return };
    let mut construtor = PathBuilder::stroke(largura);
    construtor.move_to(*primeiro);
    for ponto in resto {
        construtor.line_to(*ponto);
    }
    pintar(window, construtor, cor);
}

/// Sobe e desce o que está dentro, devagar: o bot que está respondendo. Com o sistema pedindo menos
/// movimento, fica parado.
pub fn flutuando(id: impl Into<gpui::ElementId>, filho: impl IntoElement) -> impl IntoElement {
    div().relative().flex_none().child(filho).with_animation(
        id,
        Animation::new(Duration::from_millis(1600)).repeat().with_max_fps(30.),
        |caixa, t| caixa.top(px(-(1. - (2. * PI * t).cos()))),
    )
}

// --- O trem do carregando -----------------------------------------------------------

/// A trilha da resposta cabe ao lado do texto mesmo na janela compacta.
const LARGURA_DO_TREM: f32 = 100.;
const ALTURA_DO_TREM: f32 = 24.;
const VOLTA_DO_TREM: Duration = Duration::from_millis(2400);
/// Onde o grupo começa e quanto anda numa volta: entra escondido pela esquerda e sai pela direita.
const PARTIDA_DO_TREM: f32 = -42.;
const PERCURSO_DO_TREM: f32 = 144.;
/// O grupo tem 40 de largura: a frente do orquestrador é a borda direita.
const FRENTE_DO_TREM: f32 = 40.;
const PONTOS: usize = 6;
const DIAMETRO_DO_PONTO: f32 = 4.;
/// O trecho do começo da volta em que os pontos voltam a aparecer.
const ENTRADA_DOS_PONTOS: f32 = 0.08;

fn esquerda_do_ponto(indice: usize) -> f32 {
    23. + 13. * indice as f32
}

/// Onde está a frente do orquestrador num instante `t` da volta, de 0 a 1.
fn frente_do_trem(t: f32) -> f32 {
    PARTIDA_DO_TREM + PERCURSO_DO_TREM * t + FRENTE_DO_TREM
}

/// O tamanho de cada ponto num instante `t` da volta, de 0 (sumido) a 1. Um ponto some quando a
/// frente alcança o centro dele e só volta na volta seguinte.
fn pontos_do_trem(t: f32) -> [f32; PONTOS] {
    let entrada = (t / ENTRADA_DOS_PONTOS).min(1.);
    std::array::from_fn(|indice| {
        let centro = esquerda_do_ponto(indice) + DIAMETRO_DO_PONTO / 2.;
        if frente_do_trem(t) >= centro { 0. } else { entrada }
    })
}

fn pintar_trem(bounds: Bounds<Pixels>, cor_do_bot: Rgba, t: f32, parado: bool, window: &mut Window) {
    let escala = f32::from(bounds.size.height) / ALTURA_DO_TREM;
    let em = |x: f32, y: f32| point(bounds.origin.x + px(x * escala), bounds.origin.y + px(y * escala));
    let (x, pontos, balanco) = if parado {
        (0., pontos_do_trem_parado(), 0.)
    } else {
        (PARTIDA_DO_TREM + PERCURSO_DO_TREM * t, pontos_do_trem(t), (4. * PI * t).sin())
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let g = Grade::de(bounds, LARGURA_DO_TREM, 0.);
        for (indice, tamanho) in pontos.into_iter().enumerate() {
            if tamanho > 0. {
                let centro = esquerda_do_ponto(indice) + DIAMETRO_DO_PONTO / 2.;
                let cor = if indice % 2 == 0 { cor_do_bot } else { tema::faisca() };
                g.brilho(window, centro, 12., 3.1 * tamanho, cor);
            }
        }
        let figura = |x, y, lado| Bounds::new(em(x, y), size(px(lado * escala), px(lado * escala)));
        mascotes::piloto(figura(x, 4. + balanco, 16.), cor_do_bot, Olhar::Frente, window);
        mascotes::guia(figura(x + 17., 0.5, 23.), 5. * balanco, window);
    });
}

fn pontos_do_trem_parado() -> [f32; PONTOS] {
    std::array::from_fn(|indice| if esquerda_do_ponto(indice) >= FRENTE_DO_TREM + 4. { 1. } else { 0. })
}

/// O guia atravessa a trilha de luz com o bot, na altura indicada pela conversa.
pub fn trem(id: impl Into<gpui::ElementId>, cor_do_bot: Rgba, altura: f32) -> impl IntoElement {
    let escala = altura / ALTURA_DO_TREM;
    div().flex_none().w(px(LARGURA_DO_TREM * escala)).h(px(altura)).with_animation(
        id,
        Animation::new(VOLTA_DO_TREM).repeat().with_max_fps(30.),
        move |caixa, t| {
            caixa.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx: &mut App| pintar_trem(bounds, cor_do_bot, t, cx.reduce_motion(), window),
                )
                .size_full(),
            )
        },
    )
}

// --- Ícones --------------------------------------------------------------------------

/// Os ícones da barra recolhida, numa grade de 16 por 16, em traço.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icone {
    Mais,
    Enviar,
    Pasta,
    Kanban,
    Pendencias,
    Motores,
    Cofre,
    Editar,
    /// A barra lateral com uma seta para a esquerda: recolher.
    Recolher,
    /// A mesma barra com a seta para a direita: abrir.
    Abrir,
    /// Uma seta saindo por uma porta aberta: sair deste servidor.
    Desparear,
}

pub fn icone(qual: Icone, cor: Rgba, tamanho: f32) -> Canvas<()> {
    canvas(|_, _, _| {}, move |bounds, (), window, _| pintar_icone(bounds, qual, cor, window)).flex_none().size(px(tamanho))
}

fn pintar_icone(bounds: Bounds<Pixels>, qual: Icone, cor: Rgba, window: &mut Window) {
    let g = Grade::de(bounds, 16., 0.);
    let largura = g.medida(1.5);
    match qual {
        Icone::Kanban => {
            for (x, h) in [(1., 9.), (6.4, 13.), (11.8, 6.)] {
                g.capsula(window, [x, 1.5, 3.2, h], 1., cor);
            }
        }
        Icone::Pendencias => {
            traco(
                window,
                largura,
                &[g.p(1.5, 9.), g.p(3.5, 3.), g.p(12.5, 3.), g.p(14.5, 9.), g.p(14.5, 13.), g.p(1.5, 13.), g.p(1.5, 8.5)],
                cor,
            );
            traco(window, largura, &[g.p(1.5, 8.), g.p(5.5, 8.), g.p(6.5, 10.), g.p(9.5, 10.), g.p(10.5, 8.), g.p(14.5, 8.)], cor);
        }
        Icone::Motores => {
            for (x, y) in [(5., 4.), (11., 8.), (6., 12.)] {
                traco(window, largura, &[g.p(1., y), g.p(15., y)], cor);
                g.oval(window, x, y, 1.9, 1.9, cor);
            }
        }
        Icone::Cofre => {
            let mut arco = PathBuilder::stroke(largura);
            arco.move_to(g.p(4.5, 8.));
            arco.line_to(g.p(4.5, 5.));
            arco.arc_to(point(g.medida(3.5), g.medida(3.5)), px(0.), false, true, g.p(11.5, 5.));
            arco.line_to(g.p(11.5, 8.));
            pintar(window, arco, cor);
            traco(window, largura, &[g.p(2.5, 7.), g.p(13.5, 7.), g.p(13.5, 14.), g.p(2.5, 14.), g.p(2.5, 6.5)], cor);
            traco(window, largura, &[g.p(8., 9.5), g.p(8., 12.)], cor);
        }
        Icone::Editar => {
            traco(window, largura, &[g.p(2., 14.), g.p(3., 10.), g.p(11.5, 1.5), g.p(14.5, 4.5), g.p(6., 13.), g.p(1.5, 14.)], cor);
            traco(window, largura, &[g.p(9., 4.), g.p(12., 7.)], cor);
        }
        Icone::Enviar => {
            traco(window, largura, &[g.p(8., 14.), g.p(8., 2.5)], cor);
            traco(window, largura, &[g.p(2.5, 8.), g.p(8., 2.5), g.p(13.5, 8.)], cor);
        }
        Icone::Pasta => {
            traco(
                window,
                largura,
                &[g.p(1.5, 13.), g.p(1.5, 3.), g.p(6., 3.), g.p(8., 5.), g.p(14.5, 5.), g.p(14.5, 13.), g.p(1., 13.)],
                cor,
            );
        }
        Icone::Mais => {
            traco(window, largura, &[g.p(8., 3.), g.p(8., 13.)], cor);
            traco(window, largura, &[g.p(3., 8.), g.p(13., 8.)], cor);
        }
        Icone::Recolher | Icone::Abrir => {
            let quadro = [g.p(2., 3.), g.p(14., 3.), g.p(14., 13.), g.p(2., 13.), g.p(2., 3.)];
            traco(window, largura, &quadro, cor);
            traco(window, largura, &[g.p(6., 3.), g.p(6., 13.)], cor);
            let seta = if qual == Icone::Recolher {
                [g.p(11., 6.2), g.p(9.2, 8.), g.p(11., 9.8)]
            } else {
                [g.p(9.2, 6.2), g.p(11., 8.), g.p(9.2, 9.8)]
            };
            traco(window, largura, &seta, cor);
        }
        Icone::Desparear => {
            traco(window, largura, &[g.p(8.5, 2.5), g.p(3., 2.5), g.p(3., 13.5), g.p(8.5, 13.5)], cor);
            traco(window, largura, &[g.p(6.5, 8.), g.p(13.5, 8.)], cor);
            traco(window, largura, &[g.p(10.8, 5.3), g.p(13.5, 8.), g.p(10.8, 10.7)], cor);
        }
    }
}

// --- Menos movimento ---------------------------------------------------------------------

/// Se a pessoa pediu ao sistema menos animação. Lido na partida: com ele ligado, o trem fica parado
/// e nada flutua (a GPUI desenha cada animação no estado inicial).
pub fn sistema_pede_menos_movimento() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
        let mut animar: i32 = 1;
        // SAFETY: só lê uma configuração do sistema para uma variável do tamanho de um BOOL.
        let leu = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animar).cast(), 0) };
        leu != 0 && animar == 0
    }
    #[cfg(target_os = "macos")]
    {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        false
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn os_pontos_entram_no_comeco_da_volta_e_somem_quando_a_frente_os_alcanca() {
        assert_eq!(pontos_do_trem(0.), [0.; PONTOS], "no começo da volta, os pontos ainda vão aparecer");
        assert_eq!(pontos_do_trem(ENTRADA_DOS_PONTOS), [1.; PONTOS], "o trem ainda não chegou ao primeiro ponto");
        assert_eq!(pontos_do_trem(0.99), [0.; PONTOS], "no fim da volta, todos foram alcançados");
        // Os pontos visíveis ficam sempre à frente do orquestrador.
        let mut sumiram = [false; PONTOS];
        for passo in 0..=1000 {
            let t = passo as f32 / 1000.;
            for (indice, tamanho) in pontos_do_trem(t).into_iter().enumerate() {
                let centro = esquerda_do_ponto(indice) + DIAMETRO_DO_PONTO / 2.;
                if tamanho > 0. {
                    assert!(frente_do_trem(t) < centro, "ponto {indice} sobre o orquestrador em t={t}");
                    assert!(!sumiram[indice] || t < ENTRADA_DOS_PONTOS, "ponto {indice} voltou no meio da volta");
                } else if t > ENTRADA_DOS_PONTOS {
                    sumiram[indice] = true;
                }
            }
        }
        // Os pontos somem da esquerda para a direita.
        let quando: Vec<f32> = (0..PONTOS)
            .map(|indice| {
                (0..=1000).map(|passo| passo as f32 / 1000.).find(|&t| t > ENTRADA_DOS_PONTOS && pontos_do_trem(t)[indice] == 0.).unwrap()
            })
            .collect();
        assert!(quando.windows(2).all(|par| par[0] < par[1]), "{quando:?}");
    }

    #[test]
    fn parado_o_trem_mostra_so_os_pontos_a_frente_do_orquestrador() {
        let parado = pontos_do_trem_parado();
        for (indice, tamanho) in parado.into_iter().enumerate() {
            let a_frente = esquerda_do_ponto(indice) > FRENTE_DO_TREM;
            assert_eq!(tamanho > 0., a_frente, "ponto {indice}");
        }
        assert!(parado.iter().any(|tamanho| *tamanho > 0.), "parado, ainda se vê o caminho");
    }
}
