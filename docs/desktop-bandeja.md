# Desktop: bandeja do Windows e barra de menus do macOS

Para quem vai mexer em `apps/desktop/crates/app/src/bandeja.rs`, `inicializacao.rs`, `instancia.rs` ou `menu_do_app.rs`: o que acontece quando a janela fecha, a segunda abertura do app e o "Abrir com o Windows" ou "Abrir ao entrar no Mac". As invariantes que valem para qualquer tarefa estão no [`AGENTS.md`](../AGENTS.md).

O desinstalador, que pede ao app aberto para sair, está em [`desktop-instalador-e-qa.md`](desktop-instalador-e-qa.md). O que foi visto na tela, e o que não foi, está em [`limitacoes.md`](limitacoes.md).

## Windows

- **No Windows, fechar a janela deixa o app na bandeja**: `apps/desktop/crates/app/src/bandeja.rs` põe o ícone numa janela invisível do próprio app, na thread da interface, e fechar a janela só a esconde: o app segue conectado, e o pedido de aprovação e a revisão que para na pessoa viram aviso do sistema, cujo clique traz a janela de volta.

  Quem encerra é o "Sair" do menu do ícone, ou `--sair`, que pede o mesmo ao app aberto.

  Uma segunda abertura do app não abre outro: acha o aberto pela classe da janela do ícone, que leva a identidade, e pede a ele que mostre a janela. Qualquer programa pode criar uma janela com essa classe, então só vale a de um processo deste mesmo executável, com integridade igual ou maior que a da abertura. A integridade é comparada antes do caminho, e os dois caminhos vêm do núcleo, sem tocar no disco nem na rede. A busca olha no máximo `MAXIMO_DE_CANDIDATAS` janelas; sem nenhuma aceita, o app abre normalmente.

  O estado da janela do ícone mora numa tabela da thread, e não na própria janela, onde uma mensagem de fora poderia trocá-lo. Esconder e mostrar vão pela fila de mensagens (`ShowWindowAsync`), nunca na hora, dentro de um atendimento da GPUI.

  O "Abrir com o Windows" (`inicializacao.rs`) é um valor em `HKCU\...\Run` com o nome da identidade e a linha do executável com `--na-bandeja`, que abre o app só com o ícone; só existe no build de release do Windows, e o menu o liga e desliga. Sem o ícone, a janela aparece e fechá-la encerra o app.

## macOS

- **No macOS, o mesmo papel é do ícone na barra de menus**: o módulo `mac` de `bandeja.rs` põe um `NSStatusItem` com o mesmo menu e o mesmo canal de eventos, e fechar a janela, pelo botão ou por Command+W, só a tira da tela (`orderOut`). Abrir o app de novo pelo Dock ou pelo Finder chega pelo `on_reopen` da GPUI e traz a janela: o macOS não abre um segundo app do mesmo pacote. O "Abrir ao entrar no Mac" (`inicializacao.rs`) registra o próprio app como item de login pelo `SMAppService`, só no build de release aberto do pacote (`com.awikabot.desktop`); se o macOS pedir a aprovação da pessoa, os Ajustes do Sistema abrem no lugar. O menu do app (`menu_do_app.rs`) tem "Esconder" e "Sair", com Command+H e Command+Q. A GPUI só desenha texto no macOS com o recurso `font-kit` do `gpui_platform`; sem ele, a janela sai sem nenhum texto. O ícone na barra não é uma janela do app no macOS 26: a prova o usa pela acessibilidade (`scripts/macos/menu.swift`).
