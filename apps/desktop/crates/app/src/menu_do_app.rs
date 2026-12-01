//! O menu do app na barra do macOS, com os atalhos de sempre: esconder (Command+H) e sair
//! (Command+Q). No Windows não há menu do app: quem encerra é o "Sair" do ícone da bandeja.

use gpui::{App, KeyBinding, Menu, MenuItem, actions};

actions!(app, [EsconderOApp, SairDoApp]);

/// Liga o menu e os atalhos. Chamado uma vez, na partida do app; fora do macOS não faz nada.
pub fn registrar(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    cx.on_action(|_: &EsconderOApp, cx| cx.hide());
    cx.on_action(|_: &SairDoApp, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-h", EsconderOApp, None), KeyBinding::new("cmd-q", SairDoApp, None)]);
    cx.set_menus([Menu::new("awikabot").items([
        MenuItem::action("Esconder o awikabot", EsconderOApp),
        MenuItem::separator(),
        MenuItem::action("Sair do awikabot", SairDoApp),
    ])]);
}
