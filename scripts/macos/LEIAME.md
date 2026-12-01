# Prova visual do app de desktop no macOS

A prova visual do Mac, no formato da do Windows (`scripts/desktop-prova-visual.ps1`). Sem Mac, a única tela de macOS a que o projeto tem acesso é a das máquinas do GitHub: a prova roda lá, pelo workflow `.github/workflows/macos-prova.yml`, a cada envio de uma branch do macOS (`desktop-macos` e `desktop-macos-*`), ou à mão. O relato, as capturas e o log do servidor de teste vão para um artefato da execução.

Ela instala o pacote do `empacotar.sh` em `/Applications`, como uma pessoa faria, e percorre o app pelo teclado e pelo mouse:

- **Pareamento e bots.** O app pareia pelo teclado e cria um bot pelo formulário.
- **Cartão de aprovação.** Um pedido é aprovado pelo teclado. Outro, que chega com o app fora da frente, é negado também pelo teclado.
- **Resposta parada.** Uma mensagem longa é colada no campo, enviada, e a resposta é parada pelo botão.
- **Conversa longa.** A prova carrega as mensagens anteriores, vê o botão de descer avisar de mensagem nova sem puxar a leitura para o fim e volta ao fim por ele.
- **Barra de menus.** Fechar a janela, o menu do ícone, reabrir pelo Dock e o "Abrir ao entrar no Mac".
- **Rascunho guardado.** O arquivo cifrado depois de sair, o texto de volta no campo ao abrir de novo e o arquivo apagado quando o servidor recusa o token.
- **Tema claro.** O app reaberto no tema claro do sistema.
- **Desparear com o servidor fora do ar.** O aviso na tela de pareamento, e o "Tentar de novo" depois de o servidor voltar.

As conferências que não dependem de olhar a tela, como a sessão nas Chaves, os pedidos pendentes no servidor e os aparelhos ativos, reprovam a prova no fim. O resto se confere nas capturas.

As teclas vão ao processo do app (`teclas.swift`). Os cliques e a roda vão pelo mouse do sistema, em coordenadas da área de dentro da janela, as mesmas da prova do Windows (`clique.swift`). A janela abre com 980 por 680 pontos de conteúdo, e o que fica preso embaixo, como o campo de mensagem, conta do pé dela. Um clique que cairia fora da janela não sai. Durante a prova o Dock fica escondido: na tela de 1024 por 768 da CI, ele encolheria a janela e ficaria sob os cliques do pé dela. Mudou o desenho da tela, confiram-se as coordenadas no começo de `prova-visual.sh`. O menu do ícone na barra de menus vai pela acessibilidade (`menu.swift`): no macOS 26 o ícone não é uma janela do app. O tema vem da aparência do sistema, porque o build de release ignora `AWIKA_TEMA`. A prova pede a troca ao System Events, porque gravar a preferência do sistema não muda o app.

A prova também guarda o que a máquina tem: o Metal (`metal.swift`), as permissões de acessibilidade e de gravar a tela (`permissoes.swift`) e as janelas do app (`janelas.swift`).

O servidor de teste roda na própria máquina, só em loopback, com o motor simulado, como no QA do Windows. Nada da prova toca o servidor de verdade. O token da sessão e a chave dos rascunhos nunca são impressos: a prova só pergunta às Chaves se cada item existe.

A prova nasceu em `spike/macos-ci`, no passo 1 do plano do macOS, para saber se a máquina da CI desenha, captura a tela e aceita teclas (`PLANO.md`, "Passo 5: plano do macOS").
