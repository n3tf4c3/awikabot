//! Os desenhos da interface, feitos de caminhos, sem imagem: o fantasminha de cada bot, o
//! orquestrador (o servidor, que vai na frente comendo o caminho enquanto algo carrega) e os ícones
//! da barra lateral. As cores vêm do tema; aqui só há medidas.
//!
//! Cada figura tem a sua grade. A do fantasminha tem 24 de largura e vai de -4 a 26 na altura, com
//! a antena acima do zero; a do orquestrador tem 24 por 28, com o centro do corpo em (12, 16); a dos
//! ícones, 16 por 16. O desenho do design (Claude Design, "Fantasminhas") usa as mesmas grades.

use std::f32::consts::PI;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, App, Bounds, Canvas, ContentMask, IntoElement, ParentElement, PathBuilder, Pixels, Point, Rgba, Styled,
    Window, canvas, div, point, px, size,
};

use crate::tema;

/// Para onde o fantasminha olha, que é como ele mostra o que o bot está fazendo.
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

/// A largura do fantasminha é 24 na grade, e a altura, 30.
pub const PROPORCAO_DO_FANTASMINHA: f32 = 30. / 24.;
/// A do orquestrador: 24 por 28.
pub const PROPORCAO_DO_ORQUESTRADOR: f32 = 28. / 24.;
/// A boca do orquestrador parado, em graus de cada lado: entreaberta.
pub const BOCA_ENTREABERTA: f32 = 20.;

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

    fn raio(&self, raio: f32) -> Point<Pixels> {
        point(px(raio * self.escala), px(raio * self.escala))
    }

    fn medida(&self, valor: f32) -> Pixels {
        px(valor * self.escala)
    }
}

fn pintar(window: &mut Window, construtor: PathBuilder, cor: Rgba) {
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

/// O fantasminha de um bot: cúpula, três babados embaixo, antena e os olhos.
pub fn pintar_fantasminha(bounds: Bounds<Pixels>, corpo: Rgba, olhar: Olhar, window: &mut Window) {
    let g = Grade::de(bounds, 24., -4.);
    let mut contorno = PathBuilder::fill();
    contorno.move_to(g.p(2., 11.));
    contorno.arc_to(g.raio(10.), px(0.), false, true, g.p(22., 11.));
    contorno.line_to(g.p(22., 22.));
    let babado = g.raio(10. / 3.);
    for x in [22. - 20. / 3., 22. - 40. / 3., 2.] {
        contorno.arc_to(babado, px(0.), false, true, g.p(x, 22.));
    }
    contorno.close();
    pintar(window, contorno, corpo);

    // Abaixo de 20 px, como no trem, preservar a silhueta simples. Nos retratos maiores
    // a luz no topo, a sombra na lateral e o visor dão volume sem perder a cor do bot.
    let retrato = bounds.size.width >= px(20.);
    if retrato {
        let mut sombra = PathBuilder::fill();
        sombra.move_to(g.p(22., 11.));
        sombra.line_to(g.p(22., 22.));
        sombra.arc_to(babado, px(0.), false, true, g.p(22. - 20. / 3., 22.));
        sombra.curve_to(g.p(22., 11.), g.p(21., 21.));
        sombra.close();
        pintar(window, sombra, tema::pupila().opacity(0.18));
        let mut luz = PathBuilder::stroke(g.medida(1.25));
        luz.move_to(g.p(5.6, 6.5));
        luz.curve_to(g.p(11., 3.2), g.p(7.5, 3.7));
        pintar(window, luz, tema::olho().opacity(0.52));

        let mut visor = PathBuilder::fill();
        visor.move_to(g.p(8.5, 6.5));
        visor.line_to(g.p(15.5, 6.5));
        visor.arc_to(g.raio(5.), px(0.), false, true, g.p(15.5, 16.5));
        visor.line_to(g.p(8.5, 16.5));
        visor.arc_to(g.raio(5.), px(0.), false, true, g.p(8.5, 6.5));
        visor.close();
        pintar(window, visor, tema::pupila());
        if matches!(olhar, Olhar::Parado | Olhar::Frente) {
            let mut sorriso = PathBuilder::stroke(g.medida(1.));
            sorriso.move_to(g.p(10., 18.5));
            sorriso.curve_to(g.p(14., 18.5), g.p(12., 21.));
            pintar(window, sorriso, tema::pupila());
        }
    }

    traco(window, g.medida(1.6), &[g.p(12., 1.5), g.p(12., -1.2)], corpo);
    elipse(window, g.p(12., -2.), g.raio(1.6), corpo);
    if retrato {
        elipse(window, g.p(11.6, -2.4), g.raio(0.65), tema::olho());
    }

    match olhar {
        Olhar::Xis => {
            let largura = g.medida(1.8);
            for x in [6.4, 14.] {
                traco(window, largura, &[g.p(x, 9.6), g.p(x + 3.6, 13.2)], tema::olho());
                traco(window, largura, &[g.p(x + 3.6, 9.6), g.p(x, 13.2)], tema::olho());
            }
        }
        Olhar::Fechados => {
            let largura = g.medida(1.6);
            for x in [5.8, 13.2] {
                traco(window, largura, &[g.p(x, 12.2), g.p(x + 5., 12.2)], if retrato { tema::olho() } else { tema::pupila() });
            }
        }
        Olhar::Parado | Olhar::Frente | Olhar::Cima => {
            let (dx, dy) = match olhar {
                Olhar::Frente => (1.2, 0.3),
                Olhar::Cima => (0., -1.4),
                _ => (0., 0.6),
            };
            for x in [8.3, 15.7] {
                let raios = point(g.medida(2.7), g.medida(3.3));
                elipse(window, g.p(x, 11.5), raios, tema::olho());
                elipse(window, g.p(x + dx, 11.5 + dy), g.raio(1.45), tema::pupila());
                if retrato {
                    elipse(window, g.p(x + dx - 0.45, 11. + dy), g.raio(0.5), tema::olho());
                }
            }
        }
    }
}

/// Retrato do cabeçalho e da conversa vazia, com luz ao fundo e duas estrelas.
pub fn retrato(cor: Rgba, largura: f32, olhar: Olhar) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let g = Grade::de(bounds, 80., 0.);
            for (raio, intensidade) in [(35., 0.06), (29., 0.10)] {
                elipse(window, g.p(40., 36.), g.raio(raio), cor.opacity(intensidade));
            }
            for (x, y, r) in [(10., 24., 6.), (70., 46., 4.5)] {
                let mut estrela = PathBuilder::fill();
                estrela.move_to(g.p(x, y - r));
                for (dx, dy) in [(r, 0.), (0., r), (-r, 0.), (0., -r)] {
                    estrela.curve_to(g.p(x + dx, y + dy), g.p(x, y));
                }
                estrela.close();
                pintar(window, estrela, cor);
            }
            elipse(window, g.p(64., 16.), g.raio(1.8), cor);
            elipse(window, g.p(15., 54.), g.raio(1.3), cor);
            let figura = Bounds::new(g.p(16., 6.), size(g.medida(48.), g.medida(60.)));
            pintar_fantasminha(figura, cor, olhar, window);
        },
    )
    .flex_none()
    .w(px(largura))
    .h(px(largura * 0.9))
}

/// O orquestrador: um corpo redondo que abre a boca para a direita, um olho e a antena da família,
/// puxada para trás. `boca` é quanto cada mandíbula gira, em graus.
pub fn pintar_orquestrador(bounds: Bounds<Pixels>, cor: Rgba, boca: f32, window: &mut Window) {
    let g = Grade::de(bounds, 24., 0.);
    let (cx, cy, raio) = (12., 16., 10.);
    let a = boca.to_radians();
    let no_circulo = |angulo: f32| g.p(cx + raio * angulo.cos(), cy + raio * angulo.sin());
    // O que fica na mandíbula de cima gira com ela, em torno do centro.
    let girado = |x: f32, y: f32| {
        let (dx, dy) = (x - cx, y - cy);
        let (seno, cosseno) = (-a).sin_cos();
        g.p(cx + dx * cosseno - dy * seno, cy + dx * seno + dy * cosseno)
    };

    // Ângulos da tela, com o y para baixo: a metade de cima vai de 180° a 360° passando pelo alto.
    let mut cima = PathBuilder::fill();
    cima.move_to(no_circulo(PI - a));
    cima.arc_to(g.raio(raio), px(0.), false, true, no_circulo(2. * PI - a));
    cima.close();
    pintar(window, cima, cor);
    let mut baixo = PathBuilder::fill();
    baixo.move_to(no_circulo(a));
    baixo.arc_to(g.raio(raio), px(0.), false, true, no_circulo(PI + a));
    baixo.close();
    pintar(window, baixo, cor);

    traco(window, g.medida(1.6), &[girado(9.6, 6.6), girado(7.4, 2.9)], cor);
    elipse(window, girado(7., 2.2), g.raio(1.7), cor);
    elipse(window, girado(12.8, 10.4), g.raio(2.5), tema::olho());
    elipse(window, girado(13.7, 10.6), g.raio(1.3), tema::pupila());
}

/// Um fantasminha parado, da largura pedida.
pub fn fantasminha(corpo: Rgba, largura: f32, olhar: Olhar) -> Canvas<()> {
    canvas(|_, _, _| {}, move |bounds, (), window, _| pintar_fantasminha(bounds, corpo, olhar, window))
        .flex_none()
        .w(px(largura))
        .h(px(largura * PROPORCAO_DO_FANTASMINHA))
}

/// O orquestrador parado, de boca entreaberta. É a marca do app na barra lateral.
pub fn orquestrador(largura: f32) -> Canvas<()> {
    let cor = tema::destaque();
    canvas(|_, _, _| {}, move |bounds, (), window, _| pintar_orquestrador(bounds, cor, BOCA_ENTREABERTA, window))
        .flex_none()
        .w(px(largura))
        .h(px(largura * PROPORCAO_DO_ORQUESTRADOR))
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

/// A grade do trem: 124 por 24. O fantasminha do bot vai atrás e o orquestrador na frente, comendo
/// seis pontos. Uma volta leva `VOLTA_DO_TREM`.
const LARGURA_DO_TREM: f32 = 124.;
const ALTURA_DO_TREM: f32 = 24.;
const VOLTA_DO_TREM: Duration = Duration::from_millis(2400);
/// Onde o grupo começa e quanto anda numa volta: entra escondido pela esquerda e sai pela direita.
const PARTIDA_DO_TREM: f32 = -42.;
const PERCURSO_DO_TREM: f32 = 162.;
/// O grupo tem 40 de largura: a boca do orquestrador é a borda direita.
const FRENTE_DO_TREM: f32 = 40.;
const PONTOS: usize = 6;
const DIAMETRO_DO_PONTO: f32 = 4.;
/// O trecho do começo da volta em que os pontos voltam a aparecer.
const ENTRADA_DOS_PONTOS: f32 = 0.08;

fn esquerda_do_ponto(indice: usize) -> f32 {
    30. + 14. * indice as f32
}

/// Onde está a boca do orquestrador num instante `t` da volta, de 0 a 1.
fn frente_do_trem(t: f32) -> f32 {
    PARTIDA_DO_TREM + PERCURSO_DO_TREM * t + FRENTE_DO_TREM
}

/// O tamanho de cada ponto num instante `t` da volta, de 0 (sumido) a 1. Um ponto some quando a
/// boca alcança o centro dele e só volta na volta seguinte.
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
    // Parado, o trem fica no começo do caminho, com os pontos que ele ainda não comeu à vista.
    let (x, pontos, balanco, boca) = if parado {
        (0., pontos_do_trem_parado(), 0., BOCA_ENTREABERTA)
    } else {
        // Quatro mastigadas e dois balanços do fantasminha por volta, para a volta emendar sem salto.
        let boca = 3. + 31. * (0.5 + 0.5 * (8. * PI * t).cos());
        let balanco = -(1. - (4. * PI * t).cos());
        (PARTIDA_DO_TREM + PERCURSO_DO_TREM * t, pontos_do_trem(t), balanco, boca)
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let raio = DIAMETRO_DO_PONTO / 2.;
        for (indice, tamanho) in pontos.into_iter().enumerate() {
            if tamanho > 0. {
                let centro = em(esquerda_do_ponto(indice) + raio, ALTURA_DO_TREM / 2.);
                let raio = px(raio * tamanho * escala);
                elipse(window, centro, point(raio, raio), tema::texto_secundario());
            }
        }
        let fantasma = Bounds::new(em(x, 5. + balanco), size(px(14. * escala), px(14. * PROPORCAO_DO_FANTASMINHA * escala)));
        pintar_fantasminha(fantasma, cor_do_bot, Olhar::Frente, window);
        let orquestrador = Bounds::new(em(x + 20., 0.), size(px(20. * escala), px(20. * PROPORCAO_DO_ORQUESTRADOR * escala)));
        pintar_orquestrador(orquestrador, tema::destaque(), boca, window);
    });
}

fn pontos_do_trem_parado() -> [f32; PONTOS] {
    std::array::from_fn(|indice| if esquerda_do_ponto(indice) >= FRENTE_DO_TREM + 4. { 1. } else { 0. })
}

/// O carregando de uma resposta: o orquestrador come o caminho e o fantasminha do bot vem atrás.
/// `altura` é a da linha de texto em que ele entra; a largura acompanha.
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
    fn os_pontos_entram_no_comeco_da_volta_e_somem_quando_a_boca_os_alcanca() {
        assert_eq!(pontos_do_trem(0.), [0.; PONTOS], "no começo da volta, os pontos ainda vão aparecer");
        assert_eq!(pontos_do_trem(ENTRADA_DOS_PONTOS), [1.; PONTOS], "o trem ainda não chegou ao primeiro ponto");
        assert_eq!(pontos_do_trem(0.99), [0.; PONTOS], "no fim da volta, todos foram comidos");
        // Um ponto à vista nunca está atrás da boca: nada fica por cima do orquestrador.
        let mut sumiram = [false; PONTOS];
        for passo in 0..=1000 {
            let t = passo as f32 / 1000.;
            for (indice, tamanho) in pontos_do_trem(t).into_iter().enumerate() {
                let centro = esquerda_do_ponto(indice) + DIAMETRO_DO_PONTO / 2.;
                if tamanho > 0. {
                    assert!(frente_do_trem(t) < centro, "ponto {indice} à vista atrás da boca em t={t}");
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
    fn parado_o_trem_mostra_so_os_pontos_a_frente_da_boca() {
        let parado = pontos_do_trem_parado();
        for (indice, tamanho) in parado.into_iter().enumerate() {
            let a_frente = esquerda_do_ponto(indice) > FRENTE_DO_TREM;
            assert_eq!(tamanho > 0., a_frente, "ponto {indice}");
        }
        assert!(parado.iter().any(|tamanho| *tamanho > 0.), "parado, ainda se vê o caminho");
    }
}
