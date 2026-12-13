//! Personagens vetoriais na grade de 64 × 64. Os traços menores somem nos
//! avatares de mensagem. O visor mostra a atividade mesmo sem movimento.
use super::{Grade, Olhar, elipse, pintar, traco};
use crate::tema;
use awikabot_cliente::contrato::CorDeBot;
use awikabot_cliente::cor_do_bot::ORDEM;
use gpui::{
    Background, Bounds, Canvas, PathBuilder, Pixels, Rgba, Styled, Window, canvas, fill, linear_color_stop, linear_gradient, point, px,
    size,
};

fn luz(de: Rgba, ate: Rgba) -> Background {
    linear_gradient(158., linear_color_stop(de, 0.), linear_color_stop(ate, 1.))
}

impl Grade {
    pub(super) fn capsula(&self, w: &mut Window, caixa: [f32; 4], raio: f32, cor: impl Into<Background>) {
        let [x, y, largura, altura] = caixa;
        let b = Bounds::new(self.p(x, y), size(self.medida(largura), self.medida(altura)));
        w.paint_quad(fill(b, cor).corner_radii(self.medida(raio)));
    }

    pub(super) fn oval(&self, w: &mut Window, x: f32, y: f32, rx: f32, ry: f32, cor: Rgba) {
        elipse(w, self.p(x, y), point(self.medida(rx), self.medida(ry)), cor);
    }

    pub(super) fn brilho(&self, w: &mut Window, x: f32, y: f32, r: f32, cor: Rgba) {
        let mut estrela = PathBuilder::fill();
        estrela.move_to(self.p(x, y - r));
        for (dx, dy) in [(r, 0.), (0., r), (-r, 0.), (0., -r)] {
            estrela.curve_to(self.p(x + dx, y + dy), self.p(x + dx * 0.18, y + dy * 0.18));
        }
        estrela.close();
        pintar(w, estrela, cor);
    }
}

/// O detalhe no alto identifica a cor do bot também pela silhueta.
fn adorno(g: &Grade, w: &mut Window, cor: Rgba, claro: Rgba) {
    let tipo = ORDEM.into_iter().enumerate().find(|(i, _)| tema::cor_de_bot(*i) == cor).map(|(_, c)| c);
    match tipo {
        Some(CorDeBot::Menta) => {
            for (x, y) in [(16., 3.), (48., 1.)] {
                let mut folha = PathBuilder::fill();
                folha.move_to(g.p(32., 17.));
                folha.curve_to(g.p(x, y), g.p(x, 17.));
                folha.curve_to(g.p(32., 17.), g.p(32., y));
                pintar(w, folha, luz(claro, cor));
            }
        }
        Some(CorDeBot::Ceu) => {
            g.oval(w, 32., 7., 15., 5.5, cor);
            g.oval(w, 32., 7., 10., 2., tema::olho());
        }
        Some(CorDeBot::Rosa) => {
            for (x, y) in [(25., 11.), (32., 7.), (39., 11.)] {
                g.oval(w, x, y, 6., 6., claro);
            }
        }
        _ => {
            for x in [16., 48.] {
                match tipo {
                    Some(CorDeBot::Lavanda) => g.capsula(w, [x - 5., 1., 10., 23.], 5., luz(claro, cor)),
                    Some(CorDeBot::Ambar) => {
                        g.oval(w, x, 15., 10., 10., cor);
                        g.oval(w, x, 15., 6., 6., claro);
                    }
                    _ => {
                        let sinal = if x < 32. { -1. } else { 1. };
                        let mut ponta = PathBuilder::fill();
                        ponta.move_to(g.p(x - 13. * sinal, 16.));
                        ponta.curve_to(g.p(x + 6. * sinal, 4.), g.p(x + 6. * sinal, 0.));
                        ponta.line_to(g.p(x + 9. * sinal, 29.));
                        ponta.close();
                        pintar(w, ponta, luz(claro, cor));
                    }
                }
            }
        }
    }
}

fn visor(g: &Grade, w: &mut Window, olhar: Olhar, cor: Rgba, grande: bool) {
    let branco = tema::olho();
    let vidro = tema::pupila();
    g.capsula(w, [9., 23., 46., 28.], 13., luz(vidro.blend(cor.opacity(0.24)), vidro));
    if grande {
        let mut reflexo = PathBuilder::stroke(g.medida(1.3));
        reflexo.move_to(g.p(13., 32.));
        reflexo.curve_to(g.p(23., 25.5), g.p(15., 25.5));
        pintar(w, reflexo, branco.opacity(0.25));
        for x in [16., 48.] {
            g.oval(w, x, 42., 2.6, 1.2, cor);
        }
    }
    let (dx, dy) = match olhar {
        Olhar::Frente => (2.4, 0.),
        Olhar::Cima => (0., -3.),
        _ => (0., 0.),
    };
    for x in [22., 42.] {
        match olhar {
            Olhar::Xis => {
                for d in [-3.2, 3.2] {
                    traco(w, g.medida(2.8), &[g.p(x - d, 32.), g.p(x + d, 39.)], branco);
                }
            }
            Olhar::Fechados => g.capsula(w, [x - 4., 36., 8., 2.8], 1.4, branco),
            _ => {
                g.capsula(w, [x + dx - 3.2, 30. + dy, 6.4, 11.], 3.2, luz(branco, branco.blend(cor.opacity(0.31))));
                if grande {
                    g.oval(w, x + dx - 0.7, 32.5 + dy, 1.6, 1.6, branco);
                }
            }
        }
    }
    if matches!(olhar, Olhar::Parado | Olhar::Frente) {
        let mut sorriso = PathBuilder::stroke(g.medida(2.));
        sorriso.move_to(g.p(28.5 + dx, 40.));
        sorriso.curve_to(g.p(35.5 + dx, 40.), g.p(32. + dx, 45.5));
        pintar(w, sorriso, branco);
    }
}

pub(super) fn piloto(b: Bounds<Pixels>, cor: Rgba, olhar: Olhar, w: &mut Window) {
    let g = Grade::de(b, 64., 0.);
    let claro = cor.blend(tema::olho().opacity(0.5));
    let sombra = cor.blend(tema::pupila().opacity(0.33));
    let grande = b.size.width >= px(32.);
    adorno(&g, w, cor, claro);
    for x in [14., 38.] {
        g.capsula(w, [x, 51., 12., 11.], 5.5, sombra);
    }
    g.capsula(w, [0.5, 30., 63., 16.], 7., luz(cor, sombra));
    g.capsula(w, [4., 12., 56., 45.], 20., sombra);
    g.capsula(w, [4., 11., 56., 43.], 19., luz(claro, cor));
    if grande {
        g.capsula(w, [24., 14., 16., 3.], 1.5, tema::olho().opacity(0.72));
    }
    visor(&g, w, olhar, cor, grande);
}

/// O guia tem duas asas, uma antena inclinada com faísca e uma cabine azul.
pub(super) fn guia(b: Bounds<Pixels>, voo: f32, w: &mut Window) {
    let g = Grade::de(b, 64., 0.);
    let azul = tema::casco_do_guia();
    let luz_azul = tema::luz_do_guia();
    let ouro = tema::faisca();
    let reflexo = tema::olho();
    for lado in [-1., 1.] {
        let ponta = 32. + 31.5 * lado;
        let mut asa = PathBuilder::fill();
        asa.move_to(g.p(32. + 16. * lado, 29.));
        asa.line_to(g.p(ponta, 21. + voo));
        asa.curve_to(g.p(32. + 18. * lado, 48.), g.p(ponta, 46. + voo));
        asa.close();
        pintar(w, asa, luz(luz_azul, azul));
    }
    traco(w, g.medida(3.3), &[g.p(32., 18.), g.p(40., 7.)], azul);
    g.brilho(w, 41., 7., 7., ouro);
    g.capsula(w, [22., 48., 20., 13.], 6., azul);
    g.capsula(w, [26., 55., 12., 4.], 2., luz_azul);
    g.capsula(w, [7., 13., 50., 43.], 20., luz(azul, azul.blend(tema::pupila().opacity(0.53))));
    g.capsula(w, [7., 12., 50., 40.], 19., luz(luz_azul, azul));
    g.oval(w, 28., 16., 8., 1.6, reflexo.opacity(0.65));
    visor(&g, w, Olhar::Frente, luz_azul, b.size.width >= px(30.));
    if b.size.width >= px(42.) {
        g.brilho(w, 10., 12., 4.8, luz_azul);
    }
}

pub fn avatar(cor: Rgba, largura: f32, olhar: Olhar) -> Canvas<()> {
    canvas(|_, _, _| {}, move |bounds, (), w, _| piloto(bounds, cor, olhar, w)).flex_none().size(px(largura))
}

pub fn orquestrador(largura: f32) -> Canvas<()> {
    canvas(|_, _, _| {}, move |bounds, (), w, _| guia(bounds, 0., w)).flex_none().size(px(largura))
}

/// O mesmo retrato compacto no cabeçalho e ampliado na conversa vazia.
pub fn retrato(cor: Rgba, largura: f32, olhar: Olhar) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |b, (), w, _| {
            let g = Grade::de(b, 100., 0.);
            let grande = largura > 100.;
            if grande {
                for (raio, a) in [(43., 0.06), (35., 0.09)] {
                    g.oval(w, 50., 43., raio, raio, cor.opacity(a));
                }
                g.oval(w, 50., 84., 23., 3.2, cor.opacity(0.19));
                let mut orbita = PathBuilder::stroke(g.medida(0.8));
                orbita.move_to(g.p(6., 66.));
                orbita.cubic_bezier_to(g.p(94., 23.), g.p(-6., 46.), g.p(89., 4.));
                orbita.cubic_bezier_to(g.p(6., 66.), g.p(104., 42.), g.p(15., 86.));
                pintar(w, orbita, cor.opacity(0.4));
                for (x, y, r) in [(10., 25., 4.), (88., 57., 5.), (77., 8., 2.6)] {
                    g.brilho(w, x, y, r, cor);
                }
                g.oval(w, 15., 69., 2.5, 2.5, tema::faisca());
                g.oval(w, 87., 16., 2., 2., tema::faisca());
            }
            let lado = if grande { 68. } else { 82. };
            piloto(Bounds::new(g.p((100. - lado) * 0.5, (86. - lado) * 0.5), size(g.medida(lado), g.medida(lado))), cor, olhar, w);
        },
    )
    .flex_none()
    .w(px(largura))
    .h(px(largura * 0.88))
}
