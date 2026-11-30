# Prova: o app de desktop numa máquina macOS da CI

Prova descartável do passo 5 da etapa 6 (`PLANO.md`, "Passo 5: plano do macOS"). Não é código do produto.

Sem Mac, a única tela de macOS a que o projeto tem acesso é a das máquinas do GitHub. Antes de montar pacote e prova visual em cima delas, esta prova responde:

1. **Desenho.** A máquina tem Metal, e a janela da GPUI desenha?
2. **Captura.** A captura da tela sai sem um pedido de permissão que ninguém vai aceitar?
3. **Teclado.** Teclas mandadas ao processo do app chegam aos campos? A prova pareia o app digitando o endereço e o código.
4. **Chaves.** As Chaves guardam a sessão de um `.app` com assinatura ad hoc, sem pedir senha?
5. **Aviso do sistema.** O aviso de pedido de aprovação sai, com o app fora da frente?

Roda pelo workflow `.github/workflows/macos-prova.yml`, a cada envio da branch `desktop-macos`, ou à mão. O relato, as capturas e o log do servidor de teste vão para um artefato da execução.

O servidor de teste roda na própria máquina, só em loopback, com o motor simulado, como no QA do Windows. Nada da prova toca o servidor de verdade, e o token da sessão nunca é impresso: a prova só pergunta às Chaves se o item existe.
