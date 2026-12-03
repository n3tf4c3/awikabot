//! App de desktop do awikabot. Uma janela que pareia com o servidor, guarda a sessão no cofre
//! do sistema, conversa com os bots e mostra os pedidos de aprovação, com aviso do sistema
//! quando a janela não está na frente. No Windows, fechar a janela deixa o app na bandeja; no
//! macOS, com o ícone na barra de menus.

// Em release no Windows, o app não abre um console junto.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod atualizador;
mod bandeja;
mod campo;
#[cfg(any(windows, target_os = "macos"))]
mod cofre_do_sistema;
mod confianca;
mod desenho;
mod desinstalacao;
mod edicao;
mod inicializacao;
mod instancia;
mod janela;
mod menu_do_app;
mod protecao_de_dados;
mod tema;
#[cfg(any(target_os = "macos", test))]
mod troca_do_app;

use std::sync::Arc;

use awikabot_cliente::sessao::Cofre;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use crate::janela::Janela;

/// Onde a sessão fica guardada entre uma abertura e outra.
fn cofre() -> Arc<dyn Cofre> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        Arc::new(cofre_do_sistema::CofreDoSistema::do_app())
    }
    // Num sistema sem cofre conhecido, a sessão vale só enquanto o app estiver aberto.
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Arc::new(awikabot_cliente::sessao::CofreEmMemoria::default())
    }
}

fn main() {
    // O desinstalador chama o app assim, para não sobrar credencial no computador. Nenhuma janela abre.
    if std::env::args().any(|opcao| opcao == desinstalacao::OPCAO) {
        let esvaziado = desinstalacao::esquecer_sessao(cofre().as_ref(), &awikabot_cliente::api::Api::new());
        std::process::exit(if esvaziado { 0 } else { 1 });
    }
    // O roteiro de release chama o app assim antes de publicar: o pacote é conferido pela mesma
    // regra que o atualizador de quem já instalou vai aplicar, para a versão que vai ser
    // oferecida. Nenhuma janela abre; o código de saída é a resposta.
    let mut opcoes = std::env::args().skip_while(|opcao| opcao != confianca::OPCAO_DE_CONFERIR).skip(1);
    if let Some(arquivo) = opcoes.next() {
        let versao = opcoes.next().as_deref().and_then(awikabot_cliente::atualizacao::Versao::ler);
        let aceito = match (versao, confianca::Politica::do_app()) {
            (Some(versao), Some(politica)) => {
                confianca::conferir_pacote(std::path::Path::new(&arquivo), &politica, versao).map_err(|recusa| recusa.to_string())
            }
            // Sem a versão não há o que conferir além da assinatura, e só ela não basta.
            (None, _) => Err(format!("informe a versão esperada: {} <arquivo> <x.y.z>", confianca::OPCAO_DE_CONFERIR)),
            (_, None) => Err("este app não tem regra para conferir pacotes: no macOS, ela espera a conta de desenvolvedor da Apple".into()),
        };
        if let Err(recusa) = &aceito {
            eprintln!("{recusa}");
        }
        std::process::exit(if aceito.is_ok() { 0 } else { 1 });
    }
    // Pedido ao app aberto: sair, como o "Sair" do menu do ícone. O código de saída diz se havia
    // um app aberto para receber o pedido.
    if std::env::args().any(|opcao| opcao == bandeja::OPCAO_SAIR) {
        let pedido = bandeja::pedir_a_instancia_aberta(janela::IDENTIDADE, Some(bandeja::Pedido::Sair));
        std::process::exit(if pedido { 0 } else { 1 });
    }
    // Aberto pelo Windows na entrada da sessão: começa só com o ícone na bandeja.
    let na_bandeja = std::env::args().any(|opcao| opcao == inicializacao::OPCAO_NA_BANDEJA);
    // Com o app já aberto, talvez só na bandeja, quem o abre de novo quer a janela dele, e não um
    // segundo app. O que o Windows abre na entrada da sessão não pede nada: só não abre outro.
    if bandeja::pedir_a_instancia_aberta(janela::IDENTIDADE, (!na_bandeja).then_some(bandeja::Pedido::Mostrar)) {
        return;
    }
    instancia::marcar_como_aberto(janela::IDENTIDADE);
    let aplicativo = application();
    // No macOS, abrir o app já aberto (pelo Dock, pelo Finder) traz a janela de volta, como o
    // "Abrir o awikabot" do ícone na barra de menus.
    aplicativo.on_reopen(|_| {
        #[cfg(target_os = "macos")]
        bandeja::avisar_reabertura();
    });
    aplicativo.run(move |cx: &mut App| {
        // Quem pediu ao sistema menos animação vê o carregando e os bots parados.
        cx.set_reduce_motion(desenho::sistema_pede_menos_movimento());
        campo::registrar_teclas(cx);
        janela::registrar_teclas(cx);
        janela::identificar_o_app(cx);
        menu_do_app::registrar(cx);
        // Fechar a última janela encerra o app. Com o ícone na bandeja, fechar só a esconde, e
        // quem encerra é o "Sair" do menu.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bandeja = bandeja::criar(janela::IDENTIDADE, janela::NOME_DO_APP, inicializacao::Inicializacao::do_app(janela::IDENTIDADE));
        // Sem o ícone, a janela aparece de qualquer jeito: senão não haveria como chegar ao app.
        let sem_mostrar = na_bandeja && bandeja.is_some();
        let limites = Bounds::centered(None, size(px(980.), px(680.)), cx);
        let opcoes = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(limites)),
            titlebar: Some(TitlebarOptions { title: Some(janela::NOME_DO_APP.into()), ..Default::default() }),
            window_min_size: Some(size(px(640.), px(420.))),
            show: !sem_mostrar,
            focus: !sem_mostrar,
            ..Default::default()
        };
        // Sem janela não há app: uma falha aqui encerra com a mensagem do erro.
        let janela = cx
            .open_window(opcoes, |window, cx| {
                cx.new(|cx| Janela::new(cofre(), atualizador::Configuracao::do_app(), protecao_de_dados::guarda_do_app(), window, cx))
            })
            .expect("abrir a janela do awikabot");
        janela::ligar_avisos(janela, cx);
        if let Some((bandeja, eventos)) = bandeja {
            janela::ligar_bandeja(janela, eventos, sem_mostrar, cx);
            // Sem isto, o ícone ficaria na bandeja depois de o app sair, até o mouse passar por ele.
            cx.on_app_quit(move |_| {
                bandeja.remover();
                async {}
            })
            .detach();
        }
        if !sem_mostrar {
            cx.activate(true);
        }
    });
}
