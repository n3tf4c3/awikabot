//! Campo de texto, de uma linha ou de várias.
//!
//! A GPUI não traz campo de texto pronto: quem quer um implementa `EntityInputHandler`, que é por
//! onde o sistema entrega o que a pessoa digita, inclusive acentos por tecla morta e o texto em
//! composição. A forma segue os exemplos `input` e `view_example` da própria GPUI.
//!
//! O que cada tecla faz com o texto está em `edicao.rs`, sem interface. Aqui ficam o foco, as
//! teclas, o mouse, a área de transferência e o desenho: quebra de linha, seleção, cursor que
//! pisca e a rolagem que mantém o cursor à vista, também ao arrastar o mouse para fora do campo.
//!
//! Na área de texto, Home e End vão ao começo e ao fim da linha que se vê na tela. A posição em
//! que o campo quebrou uma linha é ao mesmo tempo o fim de uma e o começo da seguinte, e o cursor
//! lembra em qual das duas está (`depois_da_quebra`).
//!
//! O campo mascarado, de uma linha, é o de um segredo, como a chave de API de um motor: desenha um
//! `MASCARA` por caractere, não copia nem recorta, e não entrega o texto a quem o pede pelo sistema.
//! Andar e apagar por palavra vão até a ponta do texto, para o cursor não contar onde cada palavra
//! acaba. O texto em si continua em `edicao.rs`, como o de qualquer campo.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, SharedString, Style, Task, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, relative, size,
};

use crate::edicao::{Edicao, Movimento, fim_da_linha_da_tela, inicio_da_linha_da_tela};
use crate::tema;

/// De quanto em quanto tempo o rolar do arrasto anda, com o mouse parado fora do campo.
const PASSO_DO_ARRASTO: Duration = Duration::from_millis(50);

/// O que o campo mascarado desenha no lugar de cada caractere do texto.
const MASCARA: char = '•';

/// O texto como o campo mascarado o desenha: um `MASCARA` por caractere.
fn mascarar(texto: &str) -> String {
    texto.chars().map(|_| MASCARA).collect()
}

/// Onde fica, no texto mascarado, uma posição do texto: depois de tantas máscaras quantos forem os
/// caracteres antes dela.
fn posicao_na_mascara(texto: &str, posicao: usize) -> usize {
    texto.char_indices().take_while(|(indice, _)| *indice < posicao).count() * MASCARA.len_utf8()
}

/// A posição do texto que corresponde a uma posição do texto mascarado. Além do fim, o fim.
fn posicao_no_texto(texto: &str, na_mascara: usize) -> usize {
    texto.char_indices().nth(na_mascara / MASCARA.len_utf8()).map_or(texto.len(), |(indice, _)| indice)
}

/// De quanto em quanto tempo o cursor acende e apaga. No Windows, o que a pessoa escolheu no
/// sistema; `None` é não piscar, como quem desligou o piscar nas opções de acessibilidade.
fn intervalo_de_piscar() -> Option<Duration> {
    #[cfg(windows)]
    {
        // SAFETY: só lê uma configuração do sistema.
        let ms = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCaretBlinkTime() };
        (ms != 0 && ms != u32::MAX).then(|| Duration::from_millis(u64::from(ms)))
    }
    #[cfg(not(windows))]
    {
        Some(Duration::from_millis(530))
    }
}

/// Onde começa cada linha da tela do parágrafo, a partir da segunda, em bytes do parágrafo.
fn quebras(paragrafo: &WrappedLine) -> Vec<usize> {
    let trechos = paragrafo.runs();
    paragrafo
        .wrap_boundaries()
        .iter()
        .filter_map(|quebra| trechos.get(quebra.run_ix)?.glyphs.get(quebra.glyph_ix).map(|letra| letra.index))
        .collect()
}

actions!(
    campo_de_texto,
    [
        Apagar,
        ApagarAdiante,
        ApagarPalavra,
        ApagarPalavraAdiante,
        Esquerda,
        Direita,
        PalavraEsquerda,
        PalavraDireita,
        InicioDaLinha,
        FimDaLinha,
        Inicio,
        Fim,
        Acima,
        Abaixo,
        SelecionarEsquerda,
        SelecionarDireita,
        SelecionarPalavraEsquerda,
        SelecionarPalavraDireita,
        SelecionarInicioDaLinha,
        SelecionarFimDaLinha,
        SelecionarInicio,
        SelecionarFim,
        SelecionarAcima,
        SelecionarAbaixo,
        SelecionarTudo,
        Copiar,
        Recortar,
        Colar,
        Desfazer,
        Refazer,
        Confirmar,
        NovaLinha,
    ]
);

const CONTEXTO: &str = "CampoDeTexto";

/// A tecla dos atalhos de copiar, colar e desfazer: Command no macOS, Ctrl nos outros.
pub fn tecla_principal() -> &'static str {
    if cfg!(target_os = "macos") { "cmd" } else { "ctrl" }
}

/// Liga as teclas do campo. Chamado uma vez, na partida do app.
pub fn registrar_teclas(cx: &mut App) {
    let contexto = Some(CONTEXTO);
    let principal = tecla_principal();
    // No macOS anda-se por palavra com Option, e ao começo e ao fim com Command e as setas.
    let de_palavra = if cfg!(target_os = "macos") { "alt" } else { "ctrl" };
    let mut teclas = vec![
        KeyBinding::new("backspace", Apagar, contexto),
        KeyBinding::new("delete", ApagarAdiante, contexto),
        KeyBinding::new(&format!("{de_palavra}-backspace"), ApagarPalavra, contexto),
        KeyBinding::new(&format!("{de_palavra}-delete"), ApagarPalavraAdiante, contexto),
        KeyBinding::new("left", Esquerda, contexto),
        KeyBinding::new("right", Direita, contexto),
        KeyBinding::new("shift-left", SelecionarEsquerda, contexto),
        KeyBinding::new("shift-right", SelecionarDireita, contexto),
        KeyBinding::new(&format!("{de_palavra}-left"), PalavraEsquerda, contexto),
        KeyBinding::new(&format!("{de_palavra}-right"), PalavraDireita, contexto),
        KeyBinding::new(&format!("{de_palavra}-shift-left"), SelecionarPalavraEsquerda, contexto),
        KeyBinding::new(&format!("{de_palavra}-shift-right"), SelecionarPalavraDireita, contexto),
        KeyBinding::new("home", InicioDaLinha, contexto),
        KeyBinding::new("end", FimDaLinha, contexto),
        KeyBinding::new("shift-home", SelecionarInicioDaLinha, contexto),
        KeyBinding::new("shift-end", SelecionarFimDaLinha, contexto),
        KeyBinding::new("up", Acima, contexto),
        KeyBinding::new("down", Abaixo, contexto),
        KeyBinding::new("shift-up", SelecionarAcima, contexto),
        KeyBinding::new("shift-down", SelecionarAbaixo, contexto),
        KeyBinding::new(&format!("{principal}-a"), SelecionarTudo, contexto),
        KeyBinding::new(&format!("{principal}-c"), Copiar, contexto),
        KeyBinding::new(&format!("{principal}-x"), Recortar, contexto),
        KeyBinding::new(&format!("{principal}-v"), Colar, contexto),
        KeyBinding::new(&format!("{principal}-z"), Desfazer, contexto),
        KeyBinding::new(&format!("{principal}-shift-z"), Refazer, contexto),
        KeyBinding::new("enter", Confirmar, contexto),
        KeyBinding::new("shift-enter", NovaLinha, contexto),
    ];
    if cfg!(target_os = "macos") {
        teclas.extend([
            KeyBinding::new("cmd-left", InicioDaLinha, contexto),
            KeyBinding::new("cmd-right", FimDaLinha, contexto),
            KeyBinding::new("cmd-shift-left", SelecionarInicioDaLinha, contexto),
            KeyBinding::new("cmd-shift-right", SelecionarFimDaLinha, contexto),
            KeyBinding::new("cmd-up", Inicio, contexto),
            KeyBinding::new("cmd-down", Fim, contexto),
            KeyBinding::new("cmd-shift-up", SelecionarInicio, contexto),
            KeyBinding::new("cmd-shift-down", SelecionarFim, contexto),
        ]);
    } else {
        teclas.extend([
            KeyBinding::new("ctrl-home", Inicio, contexto),
            KeyBinding::new("ctrl-end", Fim, contexto),
            KeyBinding::new("ctrl-shift-home", SelecionarInicio, contexto),
            KeyBinding::new("ctrl-shift-end", SelecionarFim, contexto),
            KeyBinding::new("ctrl-y", Refazer, contexto),
        ]);
    }
    cx.bind_keys(teclas);
}

/// A pessoa apertou Enter no campo.
pub struct Confirmado;

fn maior(a: Pixels, b: Pixels) -> Pixels {
    if a > b { a } else { b }
}

fn menor(a: Pixels, b: Pixels) -> Pixels {
    if a < b { a } else { b }
}

/// O texto como foi desenhado da última vez: é por ele que um ponto da tela vira posição no
/// texto, e uma posição no texto vira ponto da tela.
struct Desenho {
    area: Bounds<Pixels>,
    /// O texto desenhado: o do campo, ou a dica do campo vazio.
    texto: SharedString,
    /// Um item por parágrafo; cada um pode ocupar várias linhas da tela.
    paragrafos: Vec<WrappedLine>,
    /// Onde cada parágrafo começa no texto, em bytes.
    inicios: Vec<usize>,
    /// A que altura cada parágrafo começa, a partir do alto do texto.
    topos: Vec<Pixels>,
    altura_da_linha: Pixels,
    altura: Pixels,
    largura: Pixels,
    /// O que está desenhado é a dica do campo vazio.
    vazio: bool,
}

impl Desenho {
    /// O parágrafo em que está a posição: ele, onde começa no texto e a que altura.
    fn paragrafo_de(&self, posicao: usize) -> Option<(&WrappedLine, usize, Pixels)> {
        let qual = self.inicios.iter().rposition(|inicio| *inicio <= posicao).unwrap_or(0);
        Some((self.paragrafos.get(qual)?, *self.inicios.get(qual)?, *self.topos.get(qual)?))
    }

    /// Onde fica uma posição do texto, a partir do canto do texto, sem contar a rolagem. Na posição
    /// de uma quebra, `depois_da_quebra` escolhe o começo da linha de baixo.
    fn ponto_de(&self, posicao: usize, depois_da_quebra: bool) -> Point<Pixels> {
        if self.vazio {
            return point(px(0.), px(0.));
        }
        let Some((paragrafo, inicio, topo)) = self.paragrafo_de(posicao) else { return point(px(0.), px(0.)) };
        let no_paragrafo = (posicao - inicio).min(paragrafo.len());
        if depois_da_quebra && let Some(linha) = quebras(paragrafo).iter().position(|quebra| *quebra == no_paragrafo) {
            return point(px(0.), topo + self.altura_da_linha * (linha + 1) as f32);
        }
        let local = paragrafo.position_for_index(no_paragrafo, self.altura_da_linha).unwrap_or_default();
        point(local.x, topo + local.y)
    }

    /// A posição do texto mais próxima de um ponto dado a partir do canto do texto, e se ela é o
    /// começo de uma linha que o campo quebrou.
    fn posicao_em(&self, ponto: Point<Pixels>) -> (usize, bool) {
        if self.vazio {
            return (0, false);
        }
        let qual = self.topos.iter().rposition(|topo| *topo <= ponto.y).unwrap_or(0);
        let (Some(paragrafo), Some(inicio), Some(topo)) = (self.paragrafos.get(qual), self.inicios.get(qual), self.topos.get(qual)) else {
            return (0, false);
        };
        // Abaixo da última linha do parágrafo, vale a última linha dele.
        let ultima_linha = paragrafo.size(self.altura_da_linha).height - px(1.);
        let local = point(maior(ponto.x, px(0.)), menor(maior(ponto.y - *topo, px(0.)), ultima_linha));
        let (Ok(no_paragrafo) | Err(no_paragrafo)) = paragrafo.closest_index_for_position(local, self.altura_da_linha);
        let no_paragrafo = no_paragrafo.min(paragrafo.len());
        // Na linha da tela do ponto, a quebra que a começa é o começo dela, não o fim da de cima.
        let linha = (local.y / self.altura_da_linha).floor() as usize;
        let depois_da_quebra = linha > 0 && quebras(paragrafo).get(linha - 1) == Some(&no_paragrafo);
        (inicio + no_paragrafo, depois_da_quebra)
    }

    /// Para onde Home (`ao_fim` falso) e End levam o cursor que está em `posicao`, e se ele fica no
    /// começo de uma linha quebrada. `None` se o desenho não é do texto atual.
    fn na_linha_da_tela(&self, posicao: usize, depois_da_quebra: bool, ao_fim: bool) -> Option<(usize, bool)> {
        let (paragrafo, inicio, _) = self.paragrafo_de(posicao)?;
        let texto = self.texto.get(inicio..inicio + paragrafo.len())?;
        let no_paragrafo = posicao.checked_sub(inicio)?.min(paragrafo.len());
        let quebras = quebras(paragrafo);
        if ao_fim {
            Some((inicio + fim_da_linha_da_tela(texto, &quebras, no_paragrafo, depois_da_quebra), false))
        } else {
            let comeco = inicio_da_linha_da_tela(&quebras, no_paragrafo, depois_da_quebra);
            Some((inicio + comeco, comeco > 0))
        }
    }
}

pub struct CampoDeTexto {
    foco: FocusHandle,
    edicao: Edicao,
    dica: SharedString,
    /// Trecho ainda em composição pelo sistema (tecla morta, teclado de outro idioma).
    em_composicao: Option<Range<usize>>,
    /// Quantas linhas o campo mostra, no mínimo e no máximo. O campo de uma linha tem 1 e 1.
    linhas: (usize, usize),
    /// Na área de texto: Enter confirma (e Shift+Enter quebra a linha), ou Enter quebra a linha.
    enter_confirma: bool,
    /// O texto é um segredo: aparece mascarado e não sai do campo por cópia.
    mascarado: bool,
    desenho: Option<Desenho>,
    /// Quanto do texto ficou para fora, à esquerda (campo de uma linha) ou acima (área).
    rolagem: Point<Pixels>,
    /// O próximo desenho ajusta a rolagem para o cursor aparecer.
    revelar_cursor: bool,
    /// A coluna que as setas para cima e para baixo tentam manter.
    coluna: Option<Pixels>,
    /// O cursor está na posição de uma quebra e aparece no começo da linha de baixo.
    depois_da_quebra: bool,
    arrastando: bool,
    /// Onde o mouse estava da última vez, enquanto a pessoa arrasta.
    ultimo_ponto: Option<Point<Pixels>>,
    /// O arrasto com o mouse fora do campo segue rolando o texto, mesmo com o mouse parado.
    rolando_no_arrasto: bool,
    _rolagem_do_arrasto: Option<Task<()>>,
    /// O cursor está aceso agora. Com o campo sem o teclado, fica aceso e não pisca.
    aceso: bool,
    intervalo_de_piscar: Option<Duration>,
    piscar: Option<Task<()>>,
}

impl EventEmitter<Confirmado> for CampoDeTexto {}

impl CampoDeTexto {
    /// Campo de uma linha. Enter confirma.
    pub fn new(dica: impl Into<SharedString>, limite: usize, cx: &mut Context<Self>) -> Self {
        Self::montar(dica.into(), Edicao::new(limite, false), (1, 1), true, cx)
    }

    /// Campo de uma linha para um segredo: mostra um `MASCARA` por caractere e não copia nem
    /// recorta. Enter confirma.
    pub fn mascarado(dica: impl Into<SharedString>, limite: usize, cx: &mut Context<Self>) -> Self {
        Self { mascarado: true, ..Self::new(dica, limite, cx) }
    }

    /// Área de texto que cresce de `minimas` a `maximas` linhas e rola depois disso.
    pub fn area(
        dica: impl Into<SharedString>,
        limite: usize,
        (minimas, maximas): (usize, usize),
        enter_confirma: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let minimas = minimas.max(1);
        Self::montar(dica.into(), Edicao::new(limite, true), (minimas, maximas.max(minimas).max(2)), enter_confirma, cx)
    }

    fn montar(dica: SharedString, edicao: Edicao, linhas: (usize, usize), enter_confirma: bool, cx: &mut Context<Self>) -> Self {
        Self {
            foco: cx.focus_handle(),
            edicao,
            dica,
            em_composicao: None,
            linhas,
            enter_confirma,
            mascarado: false,
            desenho: None,
            rolagem: point(px(0.), px(0.)),
            revelar_cursor: true,
            coluna: None,
            depois_da_quebra: false,
            arrastando: false,
            ultimo_ponto: None,
            rolando_no_arrasto: false,
            _rolagem_do_arrasto: None,
            aceso: true,
            intervalo_de_piscar: intervalo_de_piscar(),
            piscar: None,
        }
    }

    pub fn texto(&self) -> &str {
        self.edicao.texto()
    }

    /// Troca o conteúdo inteiro e põe o cursor no fim. O limite vale aqui também.
    pub fn definir(&mut self, texto: &str, cx: &mut Context<Self>) {
        self.edicao.definir(texto);
        self.em_composicao = None;
        self.mudou(cx);
    }

    fn de_uma_linha(&self) -> bool {
        self.linhas.1 == 1
    }

    /// Onde uma posição do texto está no texto desenhado: no campo mascarado, as máscaras têm outro
    /// tamanho que os caracteres que escondem.
    fn na_tela(&self, posicao: usize) -> usize {
        if self.mascarado { posicao_na_mascara(self.edicao.texto(), posicao) } else { posicao }
    }

    /// A posição do texto que corresponde a uma posição do texto desenhado.
    fn no_texto(&self, na_tela: usize) -> usize {
        if self.mascarado { posicao_no_texto(self.edicao.texto(), na_tela) } else { na_tela }
    }

    /// Onde o cursor aparece, a partir do canto do texto desenhado.
    fn ponto_do_cursor(&self, desenho: &Desenho) -> Point<Pixels> {
        desenho.ponto_de(self.na_tela(self.edicao.cursor()), self.depois_da_quebra)
    }

    /// Depois de qualquer mudança no texto ou no cursor.
    fn mudou(&mut self, cx: &mut Context<Self>) {
        self.revelar_cursor = true;
        self.coluna = None;
        self.depois_da_quebra = false;
        self.reacender(cx);
        cx.notify();
    }

    /// Quem digita ou anda com o cursor o vê aceso; o piscar recomeça a contar dali.
    fn reacender(&mut self, cx: &mut Context<Self>) {
        self.aceso = true;
        if self.piscar.is_some() {
            self.piscar = self.comecar_a_piscar(cx);
        }
    }

    fn comecar_a_piscar(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let intervalo = self.intervalo_de_piscar?;
        Some(cx.spawn(async move |campo, cx| {
            loop {
                cx.background_executor().timer(intervalo).await;
                let alternou = campo.update(cx, |campo, cx| {
                    campo.aceso = !campo.aceso;
                    cx.notify();
                });
                if alternou.is_err() {
                    break;
                }
            }
        }))
    }

    fn ao_mover(&mut self, movimento: Movimento, selecionando: bool, cx: &mut Context<Self>) {
        // No campo mascarado, a palavra seguinte é a ponta do texto: o cursor não conta onde cada uma acaba.
        let movimento = match movimento {
            Movimento::PalavraEsquerda if self.mascarado => Movimento::Inicio,
            Movimento::PalavraDireita if self.mascarado => Movimento::Fim,
            outro => outro,
        };
        self.edicao.mover(movimento, selecionando);
        self.mudou(cx);
    }

    /// Home e End. Na área de texto, vão ao começo e ao fim da linha que se vê na tela; no campo de
    /// uma linha, e enquanto o texto ainda não foi desenhado, ao começo e ao fim do parágrafo.
    fn ao_ir_na_linha(&mut self, ao_fim: bool, selecionando: bool, cx: &mut Context<Self>) {
        let na_tela = self
            .desenho
            .as_ref()
            .filter(|desenho| !self.de_uma_linha() && !desenho.vazio && desenho.texto.as_ref() == self.edicao.texto())
            .and_then(|desenho| desenho.na_linha_da_tela(self.edicao.cursor(), self.depois_da_quebra, ao_fim));
        match na_tela {
            Some((alvo, depois_da_quebra)) => {
                self.edicao.mover_para(alvo, selecionando);
                self.mudou(cx);
                self.depois_da_quebra = depois_da_quebra;
            }
            None => self.ao_mover(if ao_fim { Movimento::FimDaLinha } else { Movimento::InicioDaLinha }, selecionando, cx),
        }
    }

    /// Seta para cima ou para baixo: só a área de texto tem outra linha para onde ir.
    fn ao_mover_na_vertical(&mut self, para_baixo: bool, selecionando: bool, cx: &mut Context<Self>) {
        if self.de_uma_linha() {
            cx.propagate();
            return;
        }
        let Some(desenho) = &self.desenho else { return };
        let atual = self.ponto_do_cursor(desenho);
        let coluna = *self.coluna.get_or_insert(atual.x);
        let altura_da_linha = desenho.altura_da_linha;
        let (alvo, depois_da_quebra) = if para_baixo {
            let abaixo = atual.y + altura_da_linha * 1.5;
            if abaixo >= desenho.altura { (self.edicao.texto().len(), false) } else { desenho.posicao_em(point(coluna, abaixo)) }
        } else if atual.y < altura_da_linha {
            (0, false)
        } else {
            desenho.posicao_em(point(coluna, atual.y - altura_da_linha * 0.5))
        };
        self.edicao.mover_para(alvo, selecionando);
        self.depois_da_quebra = depois_da_quebra;
        self.revelar_cursor = true;
        self.reacender(cx);
        cx.notify();
    }

    fn apagar(&mut self, para_tras: bool, por_palavra: bool, cx: &mut Context<Self>) {
        if por_palavra && self.mascarado {
            // Até a ponta do texto, pelo mesmo motivo de andar por palavra: a seleção, se houver, e
            // senão tudo o que está antes (ou depois) do cursor.
            if !self.edicao.tem_selecao() {
                self.edicao.mover(if para_tras { Movimento::Inicio } else { Movimento::Fim }, true);
            }
            self.edicao.apagar(para_tras);
        } else if por_palavra {
            self.edicao.apagar_palavra(para_tras);
        } else {
            self.edicao.apagar(para_tras);
        }
        self.em_composicao = None;
        self.mudou(cx);
    }

    fn selecionar_tudo(&mut self, _: &SelecionarTudo, _: &mut Window, cx: &mut Context<Self>) {
        self.edicao.selecionar_tudo();
        self.mudou(cx);
    }

    /// O segredo do campo mascarado não vai para a área de transferência, onde outro programa o leria.
    fn copiar(&mut self, _: &Copiar, _: &mut Window, cx: &mut Context<Self>) {
        if self.mascarado {
            return;
        }
        if let Some(copiado) = self.edicao.copiar() {
            cx.write_to_clipboard(ClipboardItem::new_string(copiado));
        }
    }

    /// No campo mascarado, recortar não faz nada: nem copia, nem apaga.
    fn recortar(&mut self, _: &Recortar, _: &mut Window, cx: &mut Context<Self>) {
        if self.mascarado {
            return;
        }
        if let Some(recortado) = self.edicao.recortar() {
            cx.write_to_clipboard(ClipboardItem::new_string(recortado));
            self.mudou(cx);
        }
    }

    fn colar(&mut self, _: &Colar, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(colado) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.edicao.inserir(&colado);
            self.em_composicao = None;
            self.mudou(cx);
        }
    }

    fn desfazer(&mut self, _: &Desfazer, _: &mut Window, cx: &mut Context<Self>) {
        if self.edicao.desfazer() {
            self.em_composicao = None;
            self.mudou(cx);
        }
    }

    fn refazer(&mut self, _: &Refazer, _: &mut Window, cx: &mut Context<Self>) {
        if self.edicao.refazer() {
            self.em_composicao = None;
            self.mudou(cx);
        }
    }

    fn confirmar(&mut self, _: &Confirmar, _: &mut Window, cx: &mut Context<Self>) {
        if self.de_uma_linha() || self.enter_confirma {
            cx.emit(Confirmado);
        } else {
            self.edicao.inserir("\n");
            self.mudou(cx);
        }
    }

    fn nova_linha(&mut self, _: &NovaLinha, _: &mut Window, cx: &mut Context<Self>) {
        if self.de_uma_linha() {
            return;
        }
        self.edicao.inserir("\n");
        self.mudou(cx);
    }

    /// A posição do texto sob um ponto da janela, e se ela é o começo de uma linha quebrada.
    fn posicao_no_ponto(&self, ponto: Point<Pixels>) -> (usize, bool) {
        match &self.desenho {
            Some(desenho) => {
                let (na_tela, depois_da_quebra) = desenho.posicao_em(ponto - desenho.area.origin + self.rolagem);
                (self.no_texto(na_tela), depois_da_quebra)
            }
            None => (self.edicao.texto().len(), false),
        }
    }

    fn ao_apertar(&mut self, evento: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (posicao, depois_da_quebra) = self.posicao_no_ponto(evento.position);
        let um_clique = evento.click_count <= 1;
        match evento.click_count {
            0 | 1 => self.edicao.mover_para(posicao, evento.modifiers.shift),
            // No campo mascarado não há palavra à vista: o clique duplo pega tudo.
            2 if !self.mascarado => self.edicao.selecionar_palavra(posicao),
            _ => self.edicao.selecionar_tudo(),
        }
        self.arrastando = um_clique;
        self.ultimo_ponto = None;
        self.mudou(cx);
        self.depois_da_quebra = um_clique && depois_da_quebra;
    }

    /// O mouse andou, em qualquer lugar da janela: quem começou a arrastar no campo continua
    /// selecionando, também com o mouse fora dele. Fora do campo, o texto rola até o mouse voltar.
    fn ao_arrastar(&mut self, evento: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.arrastando || evento.pressed_button != Some(MouseButton::Left) {
            return;
        }
        self.ultimo_ponto = Some(evento.position);
        self.estender_ate(evento.position, cx);
        if self.fora_do_texto(evento.position) && !self.rolando_no_arrasto {
            self.rolando_no_arrasto = true;
            self._rolagem_do_arrasto = Some(cx.spawn(async move |campo, cx| {
                loop {
                    cx.background_executor().timer(PASSO_DO_ARRASTO).await;
                    if !campo.update(cx, |campo, cx| campo.rolar_no_arrasto(cx)).unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
    }

    /// Um passo da rolagem do arrasto. Diz se ela segue: só enquanto a pessoa arrasta com o mouse fora do campo.
    fn rolar_no_arrasto(&mut self, cx: &mut Context<Self>) -> bool {
        match self.ultimo_ponto.filter(|ponto| self.arrastando && self.fora_do_texto(*ponto)) {
            Some(ponto) => {
                self.estender_ate(ponto, cx);
                true
            }
            None => {
                self.rolando_no_arrasto = false;
                false
            }
        }
    }

    /// Leva a ponta da seleção até a posição sob o ponto. Com o mouse fora do campo, vai pelo
    /// menos uma linha além da borda: é isso que faz o texto rolar até a ponta aparecer.
    fn estender_ate(&mut self, ponto: Point<Pixels>, cx: &mut Context<Self>) {
        let (posicao, depois_da_quebra) = self.posicao_no_ponto(self.ponto_do_arrasto(ponto));
        if posicao != self.edicao.cursor() {
            self.edicao.mover_para(posicao, true);
            self.mudou(cx);
        }
        self.depois_da_quebra = depois_da_quebra;
    }

    /// O mouse está além da borda do texto, no sentido em que o campo rola.
    fn fora_do_texto(&self, ponto: Point<Pixels>) -> bool {
        let Some(desenho) = &self.desenho else { return false };
        let area = desenho.area;
        if self.de_uma_linha() { ponto.x < area.left() || ponto.x > area.right() } else { ponto.y < area.top() || ponto.y > area.bottom() }
    }

    fn ponto_do_arrasto(&self, ponto: Point<Pixels>) -> Point<Pixels> {
        let Some(desenho) = &self.desenho else { return ponto };
        let (area, passo) = (desenho.area, desenho.altura_da_linha);
        if self.de_uma_linha() {
            let x = if ponto.x < area.left() {
                menor(ponto.x, area.left() - passo)
            } else if ponto.x > area.right() {
                maior(ponto.x, area.right() + passo)
            } else {
                ponto.x
            };
            point(x, ponto.y)
        } else {
            let y = if ponto.y < area.top() {
                menor(ponto.y, area.top() - passo)
            } else if ponto.y > area.bottom() {
                maior(ponto.y, area.bottom() + passo)
            } else {
                ponto.y
            };
            point(ponto.x, y)
        }
    }

    fn ao_soltar(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.arrastando = false;
        self.rolando_no_arrasto = false;
        self._rolagem_do_arrasto = None;
    }

    /// A roda do mouse só é da área de texto quando há texto fora de vista; senão, rola o que está em volta.
    fn ao_rolar(&mut self, evento: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desenho) = &self.desenho else { return };
        if self.de_uma_linha() || desenho.altura <= desenho.area.size.height {
            return;
        }
        self.rolagem.y -= evento.delta.pixel_delta(window.line_height()).y;
        cx.stop_propagation();
        cx.notify();
    }

    /// A faixa que o sistema quer trocar: a que ele disse, o texto em composição, ou a seleção.
    fn faixa_do_sistema(&self, faixa_utf16: Option<&Range<usize>>) -> Range<usize> {
        faixa_utf16.map(|faixa| self.edicao.faixa_de_utf16(faixa)).or(self.em_composicao.clone()).unwrap_or(self.edicao.selecao())
    }

    /// Monta o texto como vai para a tela: cores, seleção, composição e quebra de linha.
    fn compor(&self, area: Bounds<Pixels>, window: &Window) -> Desenho {
        let estilo = window.text_style();
        let altura_da_linha = window.line_height();
        let tamanho = estilo.font_size.to_pixels(window.rem_size());
        let vazio = self.edicao.texto().is_empty();
        let (mostrado, cor): (SharedString, Hsla) = if vazio {
            (self.dica.clone(), tema::texto_secundario().into())
        } else if self.mascarado {
            (mascarar(self.edicao.texto()).into(), estilo.color)
        } else {
            (self.edicao.texto().to_owned().into(), estilo.color)
        };
        let base =
            TextRun { len: mostrado.len(), font: estilo.font(), color: cor, background_color: None, underline: None, strikethrough: None };
        let na_tela = |faixa: Range<usize>| self.na_tela(faixa.start)..self.na_tela(faixa.end);
        let trechos =
            if vazio { vec![base] } else { trechos(&base, na_tela(self.edicao.selecao()), self.em_composicao.clone().map(na_tela)) };
        let quebra = (!self.de_uma_linha()).then_some(area.size.width);
        let mostrado_de_novo = mostrado.clone();
        // Um texto que não pôde ser preparado não derruba a janela: o campo fica em branco neste quadro.
        let paragrafos: Vec<WrappedLine> = window
            .text_system()
            .shape_text(mostrado, tamanho, &trechos, quebra, None)
            .map(|linhas| linhas.into_iter().collect())
            .unwrap_or_default();

        let (mut inicios, mut topos) = (Vec::with_capacity(paragrafos.len()), Vec::with_capacity(paragrafos.len()));
        let (mut inicio, mut topo, mut largura) = (0, px(0.), px(0.));
        for paragrafo in &paragrafos {
            inicios.push(inicio);
            topos.push(topo);
            inicio += paragrafo.len() + '\n'.len_utf8();
            topo += paragrafo.size(altura_da_linha).height;
            largura = maior(largura, paragrafo.width());
        }
        Desenho { area, texto: mostrado_de_novo, paragrafos, inicios, topos, altura_da_linha, altura: topo, largura, vazio }
    }

    /// Ajusta a rolagem ao texto que vai ser desenhado: mostra o cursor, se foi pedido, e não deixa sobrar vazio.
    fn acertar_rolagem(&mut self, desenho: &Desenho) {
        let visivel = desenho.area.size;
        let folga = px(2.);
        if self.revelar_cursor {
            self.revelar_cursor = false;
            let cursor = self.ponto_do_cursor(desenho);
            if self.de_uma_linha() {
                self.rolagem.x = menor(self.rolagem.x, cursor.x);
                self.rolagem.x = maior(self.rolagem.x, cursor.x + folga - visivel.width);
            } else {
                self.rolagem.y = menor(self.rolagem.y, cursor.y);
                self.rolagem.y = maior(self.rolagem.y, cursor.y + desenho.altura_da_linha - visivel.height);
            }
        }
        let (sobra_x, sobra_y) = if desenho.vazio {
            (px(0.), px(0.))
        } else if self.de_uma_linha() {
            (maior(desenho.largura + folga - visivel.width, px(0.)), px(0.))
        } else {
            (px(0.), maior(desenho.altura - visivel.height, px(0.)))
        };
        self.rolagem = point(menor(maior(self.rolagem.x, px(0.)), sobra_x), menor(maior(self.rolagem.y, px(0.)), sobra_y));
    }
}

/// Divide o texto em trechos de mesma aparência: selecionado, em composição, ou comum.
fn trechos(base: &TextRun, selecao: Range<usize>, composicao: Option<Range<usize>>) -> Vec<TextRun> {
    let tamanho = base.len;
    let mut cortes = vec![0, tamanho, selecao.start, selecao.end];
    if let Some(composicao) = &composicao {
        cortes.extend([composicao.start, composicao.end]);
    }
    cortes.retain(|corte| *corte <= tamanho);
    cortes.sort_unstable();
    cortes.dedup();
    cortes
        .windows(2)
        .map(|par| {
            let (inicio, fim) = (par[0], par[1]);
            let selecionado = selecao.start <= inicio && fim <= selecao.end;
            let em_composicao = composicao.as_ref().is_some_and(|faixa| faixa.start <= inicio && fim <= faixa.end);
            TextRun {
                len: fim - inicio,
                background_color: selecionado.then(|| tema::selecao_de_texto().into()),
                // O trecho em composição aparece sublinhado, como o sistema costuma mostrar.
                underline: em_composicao.then(|| UnderlineStyle { color: Some(base.color), thickness: px(1.), wavy: false }),
                ..base.clone()
            }
        })
        .collect()
}

impl EntityInputHandler for CampoDeTexto {
    fn text_for_range(
        &mut self,
        faixa_utf16: Range<usize>,
        faixa_real: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let faixa = self.edicao.faixa_de_utf16(&faixa_utf16);
        faixa_real.replace(self.edicao.faixa_para_utf16(&faixa));
        let texto = &self.edicao.texto()[faixa];
        if self.mascarado {
            // O sistema recebe as máscaras, com o mesmo tamanho em UTF-16 do trecho: as faixas que ele
            // pede depois continuam as mesmas, e o segredo não sai do campo.
            return Some(texto.chars().flat_map(|letra| std::iter::repeat_n(MASCARA, letra.len_utf16())).collect());
        }
        Some(texto.to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.edicao.faixa_para_utf16(&self.edicao.selecao()), reversed: self.edicao.selecao_invertida() })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.em_composicao.as_ref().map(|faixa| self.edicao.faixa_para_utf16(faixa))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.em_composicao = None;
    }

    fn replace_text_in_range(&mut self, faixa_utf16: Option<Range<usize>>, novo: &str, _: &mut Window, cx: &mut Context<Self>) {
        if faixa_utf16.is_none() && self.em_composicao.is_none() {
            // O caso comum: a pessoa digitou, e o texto entra no cursor ou no lugar da seleção.
            self.edicao.inserir(novo);
        } else {
            self.edicao.trocar_faixa(self.faixa_do_sistema(faixa_utf16.as_ref()), novo);
        }
        self.em_composicao = None;
        self.mudou(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        faixa_utf16: Option<Range<usize>>,
        novo: &str,
        _nova_selecao_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let faixa = self.faixa_do_sistema(faixa_utf16.as_ref());
        let inicio = faixa.start;
        let entraram = self.edicao.trocar_faixa(faixa, novo);
        self.em_composicao = (entraram > 0).then_some(inicio..inicio + entraram);
        self.mudou(cx);
    }

    fn bounds_for_range(
        &mut self,
        faixa_utf16: Range<usize>,
        area: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let desenho = self.desenho.as_ref()?;
        let faixa = self.edicao.faixa_de_utf16(&faixa_utf16);
        let canto = area.origin - self.rolagem;
        let (inicio, fim) = (desenho.ponto_de(self.na_tela(faixa.start), false), desenho.ponto_de(self.na_tela(faixa.end), false));
        Some(Bounds::from_corners(canto + inicio, canto + point(fim.x, fim.y + desenho.altura_da_linha)))
    }

    fn character_index_for_point(&mut self, ponto: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        self.desenho.as_ref()?;
        Some(self.edicao.para_utf16(self.posicao_no_ponto(ponto).0))
    }
}

impl Focusable for CampoDeTexto {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.foco.clone()
    }
}

/// Liga várias ações de movimento ao mesmo tratador, cada uma com o seu movimento.
macro_rules! com_movimentos {
    ($elemento:expr, $cx:expr, $( $acao:ty => $movimento:expr, $selecionando:expr; )*) => {{
        let elemento = $elemento;
        $( let elemento = elemento.on_action($cx.listener(|campo: &mut CampoDeTexto, _: &$acao, _, cx| campo.ao_mover($movimento, $selecionando, cx))); )*
        elemento
    }};
}

impl Render for CampoDeTexto {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // O cursor só pisca no campo com o teclado, na janela da frente; fora disso, fica aceso.
        if self.foco.is_focused(window) && window.is_window_active() {
            if self.piscar.is_none() {
                self.aceso = true;
                self.piscar = self.comecar_a_piscar(cx);
            }
        } else {
            self.piscar = None;
            self.aceso = true;
        }
        let borda = if self.foco.is_focused(window) { tema::destaque() } else { tema::borda_de_controle() };
        let de_uma_linha = self.de_uma_linha();
        let base = div()
            .key_context(CONTEXTO)
            .track_focus(&self.foco)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|campo, _: &Apagar, _, cx| campo.apagar(true, false, cx)))
            .on_action(cx.listener(|campo, _: &ApagarAdiante, _, cx| campo.apagar(false, false, cx)))
            .on_action(cx.listener(|campo, _: &ApagarPalavra, _, cx| campo.apagar(true, true, cx)))
            .on_action(cx.listener(|campo, _: &ApagarPalavraAdiante, _, cx| campo.apagar(false, true, cx)))
            .on_action(cx.listener(|campo, _: &Acima, _, cx| campo.ao_mover_na_vertical(false, false, cx)))
            .on_action(cx.listener(|campo, _: &Abaixo, _, cx| campo.ao_mover_na_vertical(true, false, cx)))
            .on_action(cx.listener(|campo, _: &SelecionarAcima, _, cx| campo.ao_mover_na_vertical(false, true, cx)))
            .on_action(cx.listener(|campo, _: &SelecionarAbaixo, _, cx| campo.ao_mover_na_vertical(true, true, cx)))
            .on_action(cx.listener(Self::selecionar_tudo))
            .on_action(cx.listener(Self::copiar))
            .on_action(cx.listener(Self::recortar))
            .on_action(cx.listener(Self::colar))
            .on_action(cx.listener(Self::desfazer))
            .on_action(cx.listener(Self::refazer))
            .on_action(cx.listener(Self::confirmar))
            .on_action(cx.listener(Self::nova_linha))
            .on_action(cx.listener(|campo, _: &InicioDaLinha, _, cx| campo.ao_ir_na_linha(false, false, cx)))
            .on_action(cx.listener(|campo, _: &FimDaLinha, _, cx| campo.ao_ir_na_linha(true, false, cx)))
            .on_action(cx.listener(|campo, _: &SelecionarInicioDaLinha, _, cx| campo.ao_ir_na_linha(false, true, cx)))
            .on_action(cx.listener(|campo, _: &SelecionarFimDaLinha, _, cx| campo.ao_ir_na_linha(true, true, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::ao_apertar))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::ao_soltar))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::ao_soltar))
            .on_scroll_wheel(cx.listener(Self::ao_rolar));
        let base = com_movimentos!(base, cx,
            Esquerda => Movimento::Esquerda, false;
            Direita => Movimento::Direita, false;
            PalavraEsquerda => Movimento::PalavraEsquerda, false;
            PalavraDireita => Movimento::PalavraDireita, false;
            Inicio => Movimento::Inicio, false;
            Fim => Movimento::Fim, false;
            SelecionarEsquerda => Movimento::Esquerda, true;
            SelecionarDireita => Movimento::Direita, true;
            SelecionarPalavraEsquerda => Movimento::PalavraEsquerda, true;
            SelecionarPalavraDireita => Movimento::PalavraDireita, true;
            SelecionarInicio => Movimento::Inicio, true;
            SelecionarFim => Movimento::Fim, true;
        );
        // Na conversa o contorno de foco envolve também o botão de envio.
        let compositor = !de_uma_linha && self.enter_confirma;
        base.w_full()
            .px_2()
            .overflow_hidden()
            .bg(tema::elevado())
            .border_1()
            .border_color(if compositor { tema::elevado() } else { borda })
            .rounded_md()
            .text_size(px(tema::TAMANHO_DO_TEXTO))
            .line_height(px(tema::ALTURA_DA_LINHA))
            .text_color(tema::texto())
            .when(de_uma_linha, |campo| campo.h(px(32.)).flex().items_center())
            .when(!de_uma_linha, |campo| campo.py(px(6.)))
            .child(TextoDoCampo { campo: cx.entity() })
    }
}

/// Desenha o texto do campo e avisa a janela de que ele recebe texto.
struct TextoDoCampo {
    campo: Entity<CampoDeTexto>,
}

struct TextoPronto {
    desenho: Option<Desenho>,
    cursor: PaintQuad,
}

impl IntoElement for TextoDoCampo {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextoDoCampo {
    type RequestLayoutState = ();
    type PrepaintState = TextoPronto;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let campo = self.campo.read(cx);
        let altura_da_linha = window.line_height();
        let mut estilo = Style::default();
        estilo.size.width = relative(1.).into();
        if campo.de_uma_linha() {
            estilo.size.height = altura_da_linha.into();
            return (window.request_layout(estilo, [], cx), ());
        }

        // A altura da área depende de quantas linhas o texto ocupa na largura que ela tiver.
        let (minimas, maximas) = campo.linhas;
        let texto: SharedString = campo.edicao.texto().to_owned().into();
        let do_texto = window.text_style();
        let (fonte, cor) = (do_texto.font(), do_texto.color);
        let tamanho = do_texto.font_size.to_pixels(window.rem_size());
        let medida = window.request_measured_layout(estilo, move |conhecido, disponivel, window, _| {
            let largura = conhecido.width.unwrap_or(match disponivel.width {
                AvailableSpace::Definite(largura) => largura,
                AvailableSpace::MinContent | AvailableSpace::MaxContent => px(320.),
            });
            let trecho =
                TextRun { len: texto.len(), font: fonte.clone(), color: cor, background_color: None, underline: None, strikethrough: None };
            let ocupadas = window
                .text_system()
                .shape_text(texto.clone(), tamanho, &[trecho], Some(largura), None)
                .map_or(1, |paragrafos| paragrafos.iter().map(|paragrafo| paragrafo.wrap_boundaries().len() + 1).sum::<usize>());
            size(largura, altura_da_linha * ocupadas.clamp(minimas, maximas) as f32)
        });
        (medida, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let desenho = self.campo.read(cx).compor(area, window);
        self.campo.update(cx, |campo, _| campo.acertar_rolagem(&desenho));
        let campo = self.campo.read(cx);
        let onde = area.origin - campo.rolagem + campo.ponto_do_cursor(&desenho);
        let cursor = fill(Bounds::new(onde, size(px(1.5), desenho.altura_da_linha)), tema::destaque());
        TextoPronto { desenho: Some(desenho), cursor }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        pronto: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (foco, rolagem, aceso) = {
            let campo = self.campo.read(cx);
            (campo.foco.clone(), campo.rolagem, campo.aceso)
        };
        window.handle_input(&foco, ElementInputHandler::new(area, self.campo.clone()), cx);
        // O mouse é ouvido na janela inteira: quem começou a arrastar no campo continua
        // selecionando com ele fora do campo, até soltar.
        let do_campo = self.campo.clone();
        window.on_mouse_event(move |evento: &MouseMoveEvent, fase, _, cx| {
            if fase == DispatchPhase::Bubble {
                do_campo.update(cx, |campo, cx| campo.ao_arrastar(evento, cx));
            }
        });

        let Some(desenho) = pronto.desenho.take() else { return };
        let canto = area.origin - rolagem;
        // O que rolou para fora do campo não é desenhado por cima da borda nem dos vizinhos.
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            for (paragrafo, topo) in desenho.paragrafos.iter().zip(&desenho.topos) {
                let origem = point(canto.x, canto.y + *topo);
                // Uma linha que não pôde ser desenhada não derruba a janela: fica em branco neste quadro.
                let _ = paragrafo.paint_background(origem, desenho.altura_da_linha, TextAlign::Left, None, window, cx);
                let _ = paragrafo.paint(origem, desenho.altura_da_linha, TextAlign::Left, None, window, cx);
            }
            if foco.is_focused(window) && aceso {
                window.paint_quad(pronto.cursor.clone());
            }
        });
        self.campo.update(cx, |campo, _| campo.desenho = Some(desenho));
    }
}

#[cfg(test)]
mod testes {
    //! O campo dirigido pelo teclado e pelo mouse, sem tela, pelo apoio de testes da GPUI. O que
    //! cada operação faz com o texto tem teste próprio em `edicao.rs`; aqui se confere a ligação:
    //! teclas, área de transferência, mouse, quebra de linha e rolagem.

    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;

    fn abrir(
        cx: &mut TestAppContext,
        criar: impl FnOnce(&mut Context<CampoDeTexto>) -> CampoDeTexto + 'static,
    ) -> (Entity<CampoDeTexto>, VisualTestContext) {
        cx.update(registrar_teclas);
        let janela = cx.add_window(|window, cx| {
            let campo = criar(cx);
            window.focus(&campo.focus_handle(cx), cx);
            campo
        });
        let mut cx = VisualTestContext::from_window(janela.into(), cx);
        let campo = janela.root(&mut cx).expect("raiz da janela");
        cx.run_until_parked();
        (campo, cx)
    }

    fn atalho(tecla: &str) -> String {
        format!("{}-{tecla}", tecla_principal())
    }

    fn area_do_texto(campo: &Entity<CampoDeTexto>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
        cx.run_until_parked();
        campo.read_with(cx, |campo, _| campo.desenho.as_ref().expect("o campo já foi desenhado").area)
    }

    #[gpui::test]
    fn digita_seleciona_copia_recorta_cola_e_desfaz_pelo_teclado(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::new("dica", 40, cx));
        cx.simulate_input("olá mundo");
        cx.simulate_keystrokes("shift-left shift-left shift-left shift-left shift-left");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), "mundo"));

        cx.simulate_keystrokes(&atalho("c"));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("mundo"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "olá mundo"));

        cx.simulate_keystrokes(&atalho("x"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "olá "));
        cx.simulate_keystrokes(&format!("{0} {0}", atalho("v")));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "olá mundomundo"));

        cx.simulate_keystrokes(&atalho("z"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "olá mundo"));
        cx.simulate_keystrokes(&atalho("shift-z"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "olá mundomundo"));

        // Selecionar tudo e digitar troca o conteúdo; o que foi digitado entra no lugar da seleção.
        cx.simulate_keystrokes(&atalho("a"));
        cx.simulate_input("novo");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "novo"));
        cx.simulate_keystrokes("home delete end backspace");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "ov"));
    }

    #[gpui::test]
    fn copiar_sem_selecao_nao_mexe_na_area_de_transferencia(cx: &mut TestAppContext) {
        let (_campo, mut cx) = abrir(cx, |cx| CampoDeTexto::new("dica", 40, cx));
        cx.write_to_clipboard(ClipboardItem::new_string("o que já estava lá".into()));
        cx.simulate_input("texto");
        cx.simulate_keystrokes(&format!("{} {}", atalho("c"), atalho("x")));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("o que já estava lá"));
    }

    #[gpui::test]
    fn colar_respeita_o_limite_e_tira_a_quebra_de_linha_do_campo_de_uma_linha(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::new("dica", 12, cx));
        cx.write_to_clipboard(ClipboardItem::new_string("uma\r\nduas\ntrês linhas".into()));
        cx.simulate_keystrokes(&atalho("v"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "uma duas trê"));
    }

    #[gpui::test]
    fn na_area_enter_confirma_ou_quebra_a_linha_conforme_o_uso(cx: &mut TestAppContext) {
        // Como no campo de mensagem: Enter envia, Shift+Enter quebra a linha.
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::area("dica", 200, (1, 6), true, cx));
        let confirmacoes = Rc::new(Cell::new(0));
        let contador = confirmacoes.clone();
        let _assinatura = cx.update(|_, cx| cx.subscribe(&campo, move |_, _: &Confirmado, _| contador.set(contador.get() + 1)));
        cx.simulate_input("um");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("dois");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "um\ndois"));
        cx.simulate_keystrokes("enter");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "um\ndois", "Enter não entra no texto"));
        assert_eq!(confirmacoes.get(), 1);

        // Como no campo de instruções: Enter quebra a linha e nada é confirmado.
        let (campo, mut cx) = abrir(&mut cx, |cx| CampoDeTexto::area("dica", 200, (3, 8), false, cx));
        cx.simulate_input("um");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("dois");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "um\ndois"));
        assert_eq!(confirmacoes.get(), 1);
    }

    #[gpui::test]
    fn no_campo_de_uma_linha_shift_enter_nao_faz_nada(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::new("dica", 40, cx));
        cx.simulate_input("um");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("dois");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "umdois"));
    }

    #[gpui::test]
    fn as_setas_para_cima_e_para_baixo_andam_entre_as_linhas_da_area(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::area("dica", 200, (1, 6), true, cx));
        cx.simulate_input("abc");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("def");
        cx.run_until_parked();

        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), "abc".len(), "mesma coluna, linha de cima"));
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), "abc\ndef".len()));
        // Na primeira linha, para cima vai ao começo; na última, para baixo vai ao fim.
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        cx.simulate_keystrokes("up");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), 0));
        cx.simulate_keystrokes("shift-down");
        cx.run_until_parked();
        cx.simulate_keystrokes("shift-down");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), "abc\ndef"));
    }

    #[gpui::test]
    fn clique_poe_o_cursor_arrastar_seleciona_e_duplo_clique_pega_a_palavra(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::new("dica", 80, cx));
        cx.simulate_input("primeira segunda");
        let area = area_do_texto(&campo, &mut cx);
        let meio = area.top() + area.size.height / 2.;
        let (no_comeco, no_fim) = (point(area.left() + px(1.), meio), point(area.right() - px(2.), meio));

        cx.simulate_click(no_comeco, Modifiers::none());
        campo.read_with(&cx, |campo, _| assert_eq!((campo.edicao.cursor(), campo.edicao.tem_selecao()), (0, false)));
        cx.simulate_click(no_fim, Modifiers::none());
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), "primeira segunda".len()));

        // Apertar no começo e arrastar até o fim seleciona tudo.
        cx.simulate_mouse_down(no_comeco, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(no_fim, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(no_fim, MouseButton::Left, Modifiers::none());
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), "primeira segunda"));
        // Depois de soltar, mexer o mouse não muda a seleção.
        cx.simulate_mouse_move(no_comeco, None, Modifiers::none());
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), "primeira segunda"));

        // Clique com Shift estende a seleção a partir do cursor.
        cx.simulate_click(no_comeco, Modifiers::none());
        cx.simulate_click(no_fim, Modifiers::shift());
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), "primeira segunda"));

        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: no_comeco,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), "primeira"));
    }

    #[gpui::test]
    fn o_campo_de_uma_linha_rola_para_o_cursor_ficar_a_vista(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::new("dica", 4000, cx));
        cx.simulate_input(&"palavra comprida ".repeat(120));
        cx.run_until_parked();
        let cursor_a_vista = |campo: &CampoDeTexto| {
            let desenho = campo.desenho.as_ref().expect("desenhado");
            let x = desenho.ponto_de(campo.edicao.cursor(), campo.depois_da_quebra).x - campo.rolagem.x;
            x >= px(0.) && x <= desenho.area.size.width
        };
        campo.read_with(&cx, |campo, _| {
            assert!(campo.rolagem.x > px(0.), "o texto não cabe: o começo tem de ter saído pela esquerda");
            assert!(cursor_a_vista(campo), "o cursor, no fim do texto, tem de estar dentro do campo");
        });
        cx.simulate_keystrokes("home");
        cx.run_until_parked();
        campo.read_with(&cx, |campo, _| {
            assert_eq!(campo.rolagem.x, px(0.));
            assert!(cursor_a_vista(campo));
        });
    }

    #[gpui::test]
    fn a_area_cresce_ate_o_maximo_de_linhas_e_depois_rola(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::area("dica", 4000, (1, 4), false, cx));
        let altura = |campo: &Entity<CampoDeTexto>, cx: &mut VisualTestContext| area_do_texto(campo, cx).size.height;
        let de_uma = altura(&campo, &mut cx);

        cx.simulate_input("a");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("b");
        assert_eq!(altura(&campo, &mut cx), de_uma * 2., "duas linhas de texto, duas linhas de altura");

        cx.simulate_keystrokes("enter enter enter enter enter enter");
        cx.simulate_input("fim");
        assert_eq!(altura(&campo, &mut cx), de_uma * 4., "a altura para no máximo de linhas");
        campo.read_with(&cx, |campo, _| {
            let desenho = campo.desenho.as_ref().expect("desenhado");
            assert!(campo.rolagem.y > px(0.), "o começo do texto rolou para cima");
            let y = desenho.ponto_de(campo.edicao.cursor(), campo.depois_da_quebra).y - campo.rolagem.y;
            assert!(y >= px(0.) && y + desenho.altura_da_linha <= desenho.area.size.height, "o cursor continua à vista");
        });

        // Um texto longo sem quebra de linha é quebrado na largura da área, em vez de sumir pela direita.
        campo.update(&mut cx, |campo, cx| campo.definir(&"palavra ".repeat(200), cx));
        assert_eq!(altura(&campo, &mut cx), de_uma * 4.);
        campo.read_with(&cx, |campo, _| {
            let desenho = campo.desenho.as_ref().expect("desenhado");
            assert!(desenho.altura > desenho.area.size.height, "o texto ocupa mais linhas do que cabem");
            assert!(desenho.largura <= desenho.area.size.width, "nenhuma linha passa da largura da área");
        });
    }

    // --- Linhas da tela ---------------------------------------------------------------------

    /// Um parágrafo só, com palavras diferentes, longo o bastante para a área o quebrar em várias linhas.
    fn paragrafo_longo() -> String {
        (1..=400).map(|numero| format!("p{numero}")).collect::<Vec<_>>().join(" ")
    }

    /// As quebras do parágrafo desenhado, a altura da linha e onde o cursor aparece.
    fn linhas(campo: &Entity<CampoDeTexto>, cx: &mut VisualTestContext) -> (Vec<usize>, Pixels, Point<Pixels>) {
        cx.run_until_parked();
        campo.read_with(cx, |campo, _| {
            let desenho = campo.desenho.as_ref().expect("desenhado");
            (quebras(&desenho.paragrafos[0]), desenho.altura_da_linha, desenho.ponto_de(campo.edicao.cursor(), campo.depois_da_quebra))
        })
    }

    #[gpui::test]
    fn na_area_home_e_end_vao_ao_comeco_e_ao_fim_da_linha_da_tela(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::area("dica", 4000, (1, 20), false, cx));
        let texto = paragrafo_longo();
        campo.update(&mut cx, |campo, cx| campo.definir(&texto, cx));
        let (quebras, linha, _) = linhas(&campo, &mut cx);
        assert!(quebras.len() >= 2, "o parágrafo tem de ocupar pelo menos três linhas da tela: {quebras:?}");
        let ultima = quebras.len();

        // O cursor está no fim do texto, na última linha: Home vai ao começo dela, não do parágrafo.
        cx.simulate_keystrokes("home");
        let (_, _, onde) = linhas(&campo, &mut cx);
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), quebras[ultima - 1]));
        assert_eq!(onde, point(px(0.), linha * ultima as f32), "o cursor aparece no começo da linha, não no fim da de cima");
        cx.simulate_keystrokes("end");
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), texto.len()));

        // Na linha de cima, End para antes do espaço em que ela foi quebrada, ainda nela.
        cx.simulate_keystrokes("up");
        cx.simulate_keystrokes("end");
        let (_, _, onde) = linhas(&campo, &mut cx);
        let fim = quebras[ultima - 1] - 1;
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), fim));
        assert_eq!(&texto[fim..=fim], " ");
        assert_eq!(onde.y, linha * (ultima - 1) as f32);
        // Shift+Home seleciona a linha da tela inteira, e só ela.
        cx.simulate_keystrokes("shift-home");
        let comeco = if ultima >= 2 { quebras[ultima - 2] } else { 0 };
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), &texto[comeco..fim]));

        // Ctrl+Home e Ctrl+End (no macOS, Command e as setas) continuam indo ao começo e ao fim do texto.
        let (ao_comeco, ao_fim) = if cfg!(target_os = "macos") { ("cmd-up", "cmd-down") } else { ("ctrl-home", "ctrl-end") };
        cx.simulate_keystrokes(ao_comeco);
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), 0));
        cx.simulate_keystrokes(ao_fim);
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), texto.len()));
    }

    #[gpui::test]
    fn o_clique_no_comeco_de_uma_linha_quebrada_poe_o_cursor_nela(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::area("dica", 4000, (1, 20), false, cx));
        campo.update(&mut cx, |campo, cx| campo.definir(&paragrafo_longo(), cx));
        let (quebras, linha, _) = linhas(&campo, &mut cx);
        let area = area_do_texto(&campo, &mut cx);
        cx.simulate_click(point(area.left() + px(1.), area.top() + linha * 1.5), Modifiers::none());
        let (_, _, onde) = linhas(&campo, &mut cx);
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), quebras[0]));
        assert_eq!(onde, point(px(0.), linha), "no começo da segunda linha, e não no fim da primeira");
        // O que se digita ali entra no começo da linha.
        cx.simulate_input("x");
        campo.read_with(&cx, |campo, _| assert!(campo.texto()[quebras[0]..].starts_with("xp")));
    }

    // --- Cursor que pisca ---------------------------------------------------------------------

    fn aceso(campo: &Entity<CampoDeTexto>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        campo.read_with(cx, |campo, _| campo.aceso)
    }

    #[gpui::test]
    fn o_cursor_pisca_com_o_teclado_e_fica_aceso_enquanto_a_pessoa_digita(cx: &mut TestAppContext) {
        let meio_segundo = Duration::from_millis(500);
        let (campo, mut cx) = abrir(cx, move |cx| {
            let mut campo = CampoDeTexto::new("dica", 40, cx);
            campo.intervalo_de_piscar = Some(meio_segundo);
            campo
        });
        cx.update(|window, _| window.activate_window());
        assert!(aceso(&campo, &mut cx));
        cx.executor().advance_clock(meio_segundo);
        assert!(!aceso(&campo, &mut cx), "apaga");
        cx.executor().advance_clock(meio_segundo);
        assert!(aceso(&campo, &mut cx), "e acende");

        // Quem digita vê o cursor aceso, e a contagem recomeça dali.
        cx.executor().advance_clock(meio_segundo);
        assert!(!aceso(&campo, &mut cx));
        cx.simulate_input("a");
        assert!(aceso(&campo, &mut cx));
        cx.executor().advance_clock(Duration::from_millis(300));
        assert!(aceso(&campo, &mut cx), "a contagem recomeçou na tecla");
        cx.executor().advance_clock(Duration::from_millis(250));
        assert!(!aceso(&campo, &mut cx));

        // Com a janela fora da frente, o cursor para de piscar.
        cx.deactivate_window();
        assert!(aceso(&campo, &mut cx));
        cx.executor().advance_clock(meio_segundo * 3);
        assert!(aceso(&campo, &mut cx));
    }

    #[gpui::test]
    fn sem_piscar_no_sistema_o_cursor_fica_aceso(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| {
            let mut campo = CampoDeTexto::new("dica", 40, cx);
            campo.intervalo_de_piscar = None;
            campo
        });
        cx.update(|window, _| window.activate_window());
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(600));
            assert!(aceso(&campo, &mut cx));
        }
    }

    // --- Campo mascarado -----------------------------------------------------------------------

    #[test]
    fn a_mascara_tem_um_ponto_por_caractere_e_as_posicoes_vao_e_voltam() {
        assert_eq!(mascarar(""), "");
        assert_eq!(mascarar("sk-1"), "••••");
        // Um caractere de qualquer tamanho vira uma máscara só.
        let texto = "aé😀b";
        assert_eq!(mascarar(texto), "••••");
        let posicoes: Vec<usize> = texto.char_indices().map(|(indice, _)| indice).chain([texto.len()]).collect();
        assert_eq!(posicoes, [0, 1, 3, 7, 8]);
        for (quantos_antes, posicao) in posicoes.iter().enumerate() {
            let na_mascara = posicao_na_mascara(texto, *posicao);
            assert_eq!(na_mascara, quantos_antes * MASCARA.len_utf8());
            assert_eq!(posicao_no_texto(texto, na_mascara), *posicao);
        }
        // Além do fim da máscara, o fim do texto.
        assert_eq!(posicao_no_texto(texto, 400), texto.len());
    }

    #[gpui::test]
    fn o_campo_mascarado_desenha_mascaras_e_nao_deixa_o_texto_sair(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::mascarado("Cole a chave", 600, cx));
        cx.simulate_input("sk-ant-123");
        cx.run_until_parked();
        campo.read_with(&cx, |campo, _| {
            assert_eq!(campo.texto(), "sk-ant-123", "o texto de verdade fica no campo");
            let desenho = campo.desenho.as_ref().expect("desenhado");
            assert_eq!(desenho.texto.as_ref(), "•".repeat(10), "na tela, só as máscaras");
        });

        // Copiar e recortar não levam nada para a área de transferência, e recortar não apaga.
        cx.write_to_clipboard(ClipboardItem::new_string("o que já estava lá".into()));
        cx.simulate_keystrokes(&format!("{} {} {}", atalho("a"), atalho("c"), atalho("x")));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("o que já estava lá"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "sk-ant-123"));

        // Colar vale: é como a chave chega ao campo.
        cx.simulate_keystrokes(&format!("{} backspace", atalho("a")));
        cx.write_to_clipboard(ClipboardItem::new_string("sk-ant-colada".into()));
        cx.simulate_keystrokes(&atalho("v"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "sk-ant-colada"));

        // Quem pede o texto pelo sistema recebe as máscaras, do mesmo tamanho.
        let entregue = cx.update(|window, cx| campo.update(cx, |campo, cx| campo.text_for_range(0..6, &mut None, window, cx)));
        assert_eq!(entregue.as_deref(), Some("••••••"));
    }

    #[gpui::test]
    fn no_campo_mascarado_o_clique_e_a_palavra_vao_pelas_mascaras(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::mascarado("Cole a chave", 600, cx));
        let texto = "sk-ant-api03-abc_def";
        cx.simulate_input(texto);
        let area = area_do_texto(&campo, &mut cx);
        let meio = area.top() + area.size.height / 2.;

        // O clique depois da última máscara põe o cursor no fim do texto; antes da primeira, no começo.
        cx.simulate_click(point(area.left() + px(1.), meio), Modifiers::none());
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), 0));
        cx.simulate_click(point(area.right() - px(2.), meio), Modifiers::none());
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), texto.len()));
        // O cursor aparece onde a última máscara acaba, e o clique ali volta para a mesma posição.
        let (fim_na_tela, x_do_cursor) = campo.read_with(&cx, |campo, _| {
            let desenho = campo.desenho.as_ref().expect("desenhado");
            (desenho.ponto_de(desenho.texto.len(), false).x, campo.ponto_do_cursor(desenho).x)
        });
        assert_eq!(x_do_cursor, fim_na_tela);
        cx.simulate_click(point(area.left() + fim_na_tela / 2., meio), Modifiers::none());
        campo.read_with(&cx, |campo, _| {
            let cursor = campo.edicao.cursor();
            assert!(cursor > 0 && cursor < texto.len(), "um clique no meio das máscaras cai no meio do texto: {cursor}");
        });

        // Andar por palavra vai até a ponta: o cursor não mostra onde o hífen e o sublinhado estão.
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "alt-left" } else { "ctrl-left" });
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), 0));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "alt-right" } else { "ctrl-right" });
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.cursor(), texto.len()));
        // O clique duplo pega o texto inteiro, não a palavra.
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: point(area.left() + px(4.), meio),
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), texto));
        // Apagar por palavra apaga tudo o que está antes do cursor.
        cx.simulate_keystrokes("end left left");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "alt-backspace" } else { "ctrl-backspace" });
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), "ef"));
        cx.simulate_keystrokes(&atalho("z"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), texto, "e desfazer o traz de volta"));
    }

    #[gpui::test]
    fn definir_o_campo_mascarado_vazio_esquece_o_que_havia_nele(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::mascarado("Cole a chave", 600, cx));
        cx.simulate_input("sk-ant-segredo");
        campo.update(&mut cx, |campo, cx| campo.definir("", cx));
        // Nem desfazer o traz de volta: é assim que a chave sai do campo depois de guardada.
        cx.simulate_keystrokes(&atalho("z"));
        campo.read_with(&cx, |campo, _| assert_eq!(campo.texto(), ""));
        cx.run_until_parked();
        campo.read_with(&cx, |campo, _| assert!(campo.desenho.as_ref().is_some_and(|desenho| desenho.vazio), "a dica volta"));
    }

    // --- Arrastar para fora do campo ----------------------------------------------------------

    #[gpui::test]
    fn arrastar_para_fora_da_area_segue_selecionando_e_rola_o_texto(cx: &mut TestAppContext) {
        let (campo, mut cx) = abrir(cx, |cx| CampoDeTexto::area("dica", 4000, (1, 4), false, cx));
        let texto = (1..=20).map(|numero| format!("linha {numero}")).collect::<Vec<_>>().join("\n");
        campo.update(&mut cx, |campo, cx| campo.definir(&texto, cx));
        cx.run_until_parked();
        let rolagem = |campo: &Entity<CampoDeTexto>, cx: &mut VisualTestContext| {
            cx.run_until_parked();
            campo.read_with(cx, |campo, _| campo.rolagem.y)
        };
        let no_fim = rolagem(&campo, &mut cx);
        assert!(no_fim > px(0.), "com o cursor no fim, o começo do texto rolou para cima");

        // Aperta na última linha à vista e arrasta para cima da área de texto, e para ali.
        let area = area_do_texto(&campo, &mut cx);
        let na_ultima = point(area.left() + px(1.), area.bottom() - px(4.));
        let acima = point(area.left() + px(1.), area.top() - px(2.));
        cx.simulate_mouse_down(na_ultima, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(acima, MouseButton::Left, Modifiers::none());
        assert!(rolagem(&campo, &mut cx) < no_fim, "o texto rolou para baixo, mostrando o que estava acima");

        // Com o mouse parado fora da área, o texto continua rolando até o começo.
        for _ in 0..100 {
            cx.executor().advance_clock(PASSO_DO_ARRASTO);
            if rolagem(&campo, &mut cx) == px(0.) && campo.read_with(&cx, |campo, _| campo.edicao.cursor()) == 0 {
                break;
            }
        }
        assert_eq!(rolagem(&campo, &mut cx), px(0.));
        campo.read_with(&cx, |campo, _| {
            assert_eq!(campo.edicao.cursor(), 0, "a seleção foi junto até o começo");
            assert!(campo.edicao.selecionado().starts_with("linha 1\n"));
        });

        // Solto o botão, mexer o mouse não seleciona mais, e o texto para de rolar.
        cx.simulate_mouse_up(acima, MouseButton::Left, Modifiers::none());
        let selecionado = campo.read_with(&cx, |campo, _| campo.edicao.selecionado().to_owned());
        cx.simulate_mouse_move(na_ultima, None, Modifiers::none());
        cx.executor().advance_clock(PASSO_DO_ARRASTO * 4);
        cx.run_until_parked();
        campo.read_with(&cx, |campo, _| assert_eq!(campo.edicao.selecionado(), selecionado));

        // Para baixo, com o mouse bem longe do campo, fora dele, na janela: a seleção vai até a
        // última linha, na coluna do mouse, e o texto rola até ela.
        let ultima_linha = texto.rfind('\n').expect("várias linhas") + 1;
        let na_primeira = point(area.left() + px(1.), area.top() + px(4.));
        let longe = point(area.left() + px(1.), area.bottom() + px(200.));
        let campo_inteiro = cx.update(|window, _| window.bounds());
        assert!(longe.y < campo_inteiro.size.height, "o ponto ainda está dentro da janela");
        cx.simulate_mouse_down(na_primeira, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(longe, MouseButton::Left, Modifiers::none());
        for _ in 0..100 {
            cx.executor().advance_clock(PASSO_DO_ARRASTO);
            cx.run_until_parked();
            if campo.read_with(&cx, |campo, _| campo.edicao.cursor()) == ultima_linha {
                break;
            }
        }
        assert_eq!(rolagem(&campo, &mut cx), no_fim, "o texto rolou de volta até a última linha");
        campo.read_with(&cx, |campo, _| {
            assert_eq!(campo.edicao.cursor(), ultima_linha);
            assert!(campo.edicao.selecionado().starts_with("linha 1\n") && campo.edicao.selecionado().ends_with("linha 19\n"));
        });
        cx.simulate_mouse_up(longe, MouseButton::Left, Modifiers::none());
    }
}
