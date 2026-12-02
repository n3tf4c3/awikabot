# Desktop: executável de distribuição, instalador e QA no Sandbox

Para quem vai mexer em `apps/desktop/distribuicao/windows` (compilar, empacotar, instalador, QA no Sandbox), nas licenças de terceiros ou nas dependências do desktop. O resumo das regras gerais está no [`AGENTS.md`](../AGENTS.md); aqui está o texto completo.

Os comandos estão em [`desktop.md`](desktop.md#comandos). O pacote do macOS está em [`desktop-pacote-macos.md`](desktop-pacote-macos.md), e as etapas do release, em [`release-desktop.md`](release-desktop.md).

## Executável e instalador

- **Executável público sem rastro da máquina**: o executável que vai ser distribuído sai de `apps/desktop/distribuicao/windows/compilar.ps1`, nunca de um `cargo build` comum, que grava nele o nome de usuário de quem compilou. O script troca os caminhos da máquina por nomes neutros e confere o resultado antes de entregar. O runtime do C++ vai embutido em todo build (`apps/desktop/.cargo/config.toml`).
- **Instalador do desktop só para o usuário**: `apps/desktop/distribuicao/windows/instalador.iss` (Inno Setup) instala sem administrador, em `%LOCALAPPDATA%\Programs\awikabot`, e o atalho carrega a identidade do app. Não mexe em PATH, firewall nem serviços, e não grava a inicialização do Windows: o "Abrir com o Windows" é o app quem grava, a pedido da pessoa. A identidade está em dois lugares, `IDENTIDADE` em `janela.rs` e no roteiro do instalador, e o QA confere que batem.
- **Inno Setup em versão fixa para o pacote publicável**: `$script:VersaoDoInnoSetup`, em `apps/desktop/distribuicao/windows/comum.ps1`. O roteiro do instalador informa a versão do compilador que o montou, o `empacotar.ps1` a grava no `build-info.json` e não assina com outra, e o `conferir-artefatos.ps1` só passa a fixada. Pacote sem assinatura, como o da CI, pode sair de outra versão. Trocar de versão é mudar esse valor.
- **Desinstalar não deixa credencial**: o desinstalador chama o app com `--esquecer-sessao`, que revoga o token por melhor esforço e esvazia o cofre, e tira o registro da identidade e o "Abrir com o Windows". Com o app aberto, também só na bandeja, ele pede para sair dele antes: o app cria uma marca com o nome da identidade enquanto está aberto (`instancia.rs`).

## Assinatura

- **Assinatura só à mão**: o certificado é em nuvem e pede sessão aberta no computador de quem assina; a chave nunca vai para a CI nem para o repositório. O `empacotar.ps1` recebe só a impressão digital. Pacote sem assinatura serve para o QA, nunca para publicar.
- **Quem assina o instalador é o Inno Setup, não um passo depois dele**: com `-Assinar`, o `empacotar.ps1` entrega a ferramenta de assinatura ao compilador (`SignTool` no `instalador.iss`), que assina o instalador, o desinstalador e a cópia do programa de instalação que o instalador extrai e roda. Assinar só o arquivo final deixa essas partes sem assinatura, e o Smart App Control bloqueia a instalação. Quem prova isso é o QA no Sandbox com pacote assinado e o Smart App Control ligado.

## QA no Sandbox

- **Instalador se confere no Sandbox, nunca neste computador**: `qa-sandbox.ps1` roda o roteiro numa máquina descartável, sem rede, e traz um `result.json`.

  Os roteiros que rodam lá dentro (`qa-sandbox-dentro.ps1` e `ver-atualizacao-dentro.ps1`) instalam o app e desligam a máquina no fim: nunca são chamados direto. Os dois começam por uma guarda, que para fora da conta do Sandbox antes de qualquer outra instrução; o teste confere isso lendo o roteiro, sem executá-lo (`Get-ProblemasDaGuardaDoSandbox`, em `comum.ps1`). A guarda é uma rede para o engano e não muda a regra: para provar que ela recusa, roda-se o teste, nunca o roteiro.

  Um Sandbox por vez: há Sandbox aberto quando o `wsb list` lista um ambiente, ou quando existe a janela dele ou a máquina, e o processo de fundo do aplicativo, `WindowsSandboxServer`, que vive sem Sandbox nenhum, não conta (`Get-SandboxAberto`, em `comum.ps1`). Os scripts não procuram processo por conta própria.

  O `wsb` e a janela do Sandbox partem da pasta do Windows (`PastaDosProgramasDoSandbox` e `Start-WindowsSandbox`, em `comum.ps1`): quem sobe o `WindowsSandboxServer` passa a ele a própria pasta, e ele a segura até a conta sair, o que impediria de apagar o worktree do release.

  Mudou o instalador ou o que ele instala, roda o QA. O Smart App Control só é desligado dentro do Sandbox, a pedido, para pacote sem assinatura.

## Licenças e dependências

- **Licenças de terceiros no pacote, com lista de aceitas**: `apps/desktop/distribuicao/licencas-de-terceiros.mjs` junta o texto das licenças do que entra no executável e para o pacote se aparecer uma licença fora da lista. Licença nova entra na lista por decisão, não por conveniência.
- **Vulnerabilidade em dependência do desktop para o pacote**: `cargo deny check advisories sources` (`apps/desktop/deny.toml`) e `avisos-osv.mjs`, que consulta a OSV. Aviso aceito entra no arquivo com motivo e data. Dependência sem manutenção que vem por dentro da GPUI é listada e não para. Repositório Git novo como origem de dependência entra na lista do `deny.toml` por decisão.
