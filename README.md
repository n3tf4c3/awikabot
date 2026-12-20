# awikabot

Um servidor que mantém agentes de IA rodando, e apps para conversar com eles e aprovar o que eles querem fazer.

Cada bot é uma conversa com um motor de agente (Claude Code ou Codex) que trabalha numa pasta própria no servidor. O bot lê os arquivos da pasta dele sem perguntar. Gravar um arquivo ou rodar um comando vira um pedido de aprovação, mostrado inteiro num cartão no celular ou no computador. A ação só roda depois do "Aprovar".

```text
celular / desktop ── HTTPS ──▶ túnel ──▶ servidor (Docker) ──▶ motor do bot ──▶ pasta do bot
                     ◀── texto aos poucos e pedidos de aprovação ──
```

Licença MIT.

## Capturas de tela

![App desktop do awikabot: lista de bots na lateral esquerda e tela de conversa com um bot em tema escuro.](docs/imagens/desktop-conversa.png)

![App desktop do awikabot: quadro Kanban geral acompanhando tarefas em andamento e concluídas entre múltiplos bots.](docs/imagens/desktop-kanban.png)

*Capturas do app desktop em Rust/GPUI com bots fictícios de demonstração (`Hora`, `Lia` e `Caio`).*

## Estado

| Parte | Situação |
|---|---|
| Servidor | Roda em Docker, em arm64 e amd64. Em uso num Orange Pi 5, com acesso de fora por túnel da Cloudflare. |
| App de desktop, Windows | Publicado, com instalador assinado e atualização automática. Ver [Releases](https://github.com/n3tf4c3/awikabot/releases). |
| App de desktop, macOS | Pacote universal (`.app` e `.dmg`) montado e testado na CI, com assinatura ad hoc só para teste; ainda sem assinatura da Apple nem publicação. |
| App de celular (iOS e Android) | Feito em Expo. Ainda sem build de loja: roda pelo Expo Go, a partir do código. |
| Motores | Claude Code e Codex prontos. Antigravity em prova, desligado por padrão. |
| Aviso push | Escrito e testado, mas ainda não chega a nenhum aparelho: falta o projeto na conta Expo. |

As limitações conhecidas estão em [`docs/limitacoes.md`](docs/limitacoes.md). O plano e o resultado de cada etapa estão no [`PLANO.md`](PLANO.md).

## Como funciona

- **Um servidor por dono.** O servidor guarda um login de motor só. Cada pessoa sobe o próprio servidor e entra com a própria conta pelo fluxo da CLI do motor. O awikabot nunca recebe, guarda nem repassa esse login.
- **Pareamento por código.** O servidor gera um código de uso único; o app troca o código por um token do aparelho. O servidor guarda só o hash do token. Revogar um aparelho corta o acesso dele na hora.
- **O motor pede, a pessoa aprova.** Todo comando e toda gravação passam por um cartão que mostra a ação inteira (até 4.000 caracteres; o que não cabe é negado). Gravar fora da pasta do bot, ou na configuração do motor dentro dela, é negado sem cartão. O motor roda sem modificação, numa versão fixada na imagem, com a configuração gerenciada fora do alcance do bot.
- **Só a API sai do host.** O servidor ouve em loopback. O acesso de fora entra por um túnel que só alcança a porta da API. O contêiner roda sem root, sem capacidades e com o sistema de arquivos somente leitura fora do volume.
- **Queda não perde o que chegou.** O texto da resposta vai para o banco enquanto chega. Na volta, o turno interrompido aparece como falha e nada roda de novo sozinho.

## Subir o servidor

Precisa de Docker com Compose, num host arm64 ou amd64, e da conta de um dos motores.

1. Clonar o repositório e montar a imagem, a partir da raiz:

   ```sh
   git clone https://github.com/n3tf4c3/awikabot.git
   cd awikabot
   docker compose -f deploy/compose.yaml build
   ```

2. Entrar com a conta do motor, uma vez. Quem faz é a pessoa dona da conta:

   ```sh
   # Claude Code
   docker compose -f deploy/compose.yaml run --rm -it --entrypoint claude server auth login
   # Codex, só para quem usa bots nele
   docker compose -f deploy/compose.yaml run --rm -it --entrypoint codex server login --device-auth
   ```

3. Subir o servidor e conferir a saúde:

   ```sh
   docker compose -f deploy/compose.yaml up -d
   curl -s http://127.0.0.1:8790/healthz
   ```

   Esperado: `{"status":"ok"}`. O servidor ouve só em `127.0.0.1:8790` no host.

4. Abrir o acesso de fora, para o celular e para computadores fora da rede: um túnel nomeado da Cloudflare, que sobe com o perfil `tunel` e lê o token de `deploy/.env`. O passo a passo, o que o túnel alcança e o que fica exposto estão em [`docs/tunel.md`](docs/tunel.md).

5. Gerar um código de pareamento para cada aparelho:

   ```sh
   docker compose -f deploy/compose.yaml exec server node /app/server.mjs parear
   ```

O mesmo comando `node /app/server.mjs` lista e revoga aparelhos (`dispositivos`, `revogar <id>`, `revogar-todos`) e faz a cópia do banco com o servidor no ar (`backup <arquivo>`). A lista completa está no [`AGENTS.md`](AGENTS.md), e o que cada comando faz, em [`docs/servidor.md`](docs/servidor.md).

### Atualizar

Trocar o código por uma versão nova, montar a imagem de novo e `docker compose -f deploy/compose.yaml up -d`. As migrações do banco rodam sozinhas na partida. Uma imagem mais antiga não abre um banco que uma mais nova já migrou: faça um backup antes de atualizar.

### Backup e restauração

- `deploy/backup.sh <pasta>` junta o banco, as pastas dos bots e as conversas dos motores, sem o login. O arquivo traz conversas e aparelhos: guarde-o cifrado.
- `deploy/restaurar.sh <arquivo>` só restaura com o servidor parado e num volume sem dados. Todos os aparelhos precisam parear de novo depois.

O que cada script confere, e por quê, está em [`docs/backup-e-restauracao.md`](docs/backup-e-restauracao.md) e no fluxo O1 de [`docs/fluxos.md`](docs/fluxos.md).

## Usar

### Desktop, Windows

Baixe o instalador `awikabot-<versão>-windows-x64.exe` do [release mais recente](https://github.com/n3tf4c3/awikabot/releases/latest) e confira o SHA-256 que está nas notas. A instalação é só para o seu usuário, sem administrador, em `%LOCALAPPDATA%\Programs\awikabot`, e não mexe em PATH, inicialização do Windows, firewall nem serviços.

Na primeira tela, informe o endereço do servidor (`https://` pelo túnel, ou `http://localhost:8790` no próprio host), o código de pareamento e um nome para o computador. A sessão fica no Gerenciador de Credenciais do Windows, nunca num arquivo.

O app consulta as versões publicadas no máximo uma vez por dia, sem enviar credencial, e só instala uma versão nova a pedido. Antes de instalar, confere tamanho, SHA-256 e a assinatura do pacote. A consulta pode ser desligada na tela. Desinstalar revoga o token no servidor e esvazia o cofre.

### Celular

Ainda não há build de loja. Para usar hoje, rode o app pelo [Expo Go](https://expo.dev/go) a partir do código (ver [Desenvolver](#desenvolver)) e pareie com o endereço `https://` do túnel. O app só aceita `https://`, menos `localhost` e endereços de rede privada. O servidor do compose não ouve na rede local, então o celular chega a ele pelo túnel.

### No dia a dia

- Crie um bot com nome, instruções, motor, modelo e esforço. O motor é escolhido na criação e não muda depois.
- A resposta chega aos poucos. "Parar" interrompe o turno e guarda o que já tinha chegado.
- Quando o bot quer gravar ou rodar algo, a conversa mostra o cartão. Sem resposta em 15 minutos, o pedido expira e a ação não roda.

## Desenvolver

Monorepo com pnpm workspaces. O app de desktop é um workspace Cargo à parte.

```text
apps/server     servidor Node 24 (Hono, SQLite embutido); roda em contêiner, com o motor na imagem
apps/mobile     app Expo (iOS e Android)
apps/desktop    app de desktop em Rust com GPUI; workspace Cargo, fora do pnpm
packages/core   contratos e validação compartilhados (zod), sem framework
deploy/         compose do servidor e scripts de backup e restauração
docs/           regras de cada área, mapa de fluxos, decisões que fogem do padrão e limitações
scripts/        runbook de verificação em forma de comando, e o desenho do ícone
spike/          provas descartáveis; não é código do produto
```

Requisitos: Node 24 (`.nvmrc`), pnpm na versão de `packageManager` (`corepack enable` resolve), e, para o desktop, o Rust de `apps/desktop/rust-toolchain.toml`.

| Comando, da raiz | O que faz |
|---|---|
| `pnpm install --frozen-lockfile` | instala as dependências |
| `pnpm server` | servidor em modo de desenvolvimento |
| `pnpm mobile` | inicia o Expo; abra no Expo Go |
| `pnpm lint`, `pnpm typecheck`, `pnpm test` | a suíte de todos os workspaces |
| `pnpm server:build` | empacota o servidor em `apps/server/dist/server.mjs` |
| `pnpm verificar` | sobe o build do servidor com um motor simulado e percorre os fluxos do mapa |

Para o desktop, também na raiz, os atalhos chamam o Cargo dentro de `apps/desktop` para carregar a configuração do projeto.

| Comando | O que faz |
|---|---|
| `pnpm desktop:build` e `pnpm desktop:run` | compila em debug ou abre o app |
| `pnpm desktop:test` | empacota o servidor e testa o cliente e a janela com o motor simulado |
| `pnpm desktop:check`, `pnpm desktop:fmt` e `pnpm desktop:clippy` | confere compilação, formatação e lint |
| `pnpm desktop:cache` | no Windows, lista os [candidatos à limpeza](docs/desktop.md#cache-do-cargo-no-windows) sem excluir arquivos |

Antes de contribuir, leia o [`AGENTS.md`](AGENTS.md): ele lista as convenções e as invariantes de segurança que o código mantém, o que conferir a cada mudança e, no índice, o doc com as regras da área em que você vai mexer. A `main` só recebe PR com a CI aprovada. Ative o gancho de pre-push, que procura segredos com o [Gitleaks](https://github.com/gitleaks/gitleaks/releases) antes de publicar:

```sh
git config core.hooksPath .githooks
```

## Documentos

| Arquivo | O que tem |
|---|---|
| [`AGENTS.md`](AGENTS.md) | estrutura, comandos, as invariantes que valem para qualquer tarefa e o índice dos docs de cada área |
| [`PLANO.md`](PLANO.md) | o plano, as premissas e o resultado de cada etapa |
| [`docs/fluxos.md`](docs/fluxos.md) | os fluxos do produto e o teste que cobre cada um |
| [`docs/decisoes.md`](docs/decisoes.md) | decisões que fogem do padrão, com a alternativa descartada |
| [`docs/tunel.md`](docs/tunel.md) | o túnel da Cloudflare: ligar, trocar o token, o que fica exposto |
| [`docs/release-desktop.md`](docs/release-desktop.md) | o roteiro de release do app de desktop e as regras que os scripts dele mantêm |
| [`docs/servidor.md`](docs/servidor.md) | regras do servidor: comandos, banco, rede, pareamento, fluxo de eventos, turnos |
| [`docs/aprovacoes.md`](docs/aprovacoes.md) | política de ferramentas, cartão, decisores, histórico e lista de pedidos |
| [`docs/motores.md`](docs/motores.md) | Claude Code, Codex e Antigravity: chamada, catálogo e a trava de cada um |
| [`docs/aviso-push.md`](docs/aviso-push.md) | o aviso push, no servidor e no celular |
| [`docs/backup-e-restauracao.md`](docs/backup-e-restauracao.md) | backup, backup diário e restauração |
| [`docs/celular.md`](docs/celular.md) | regras do app de celular |
| [`docs/desktop.md`](docs/desktop.md) | regras do app de desktop, os comandos dele e o índice dos docs de bandeja, rascunhos, atualização, instalador e pacote do macOS |
| [`docs/limitacoes.md`](docs/limitacoes.md) | o que ainda não funciona, o que só foi provado em parte e o que nunca foi visto |
| [`docs/auditoria-achados.md`](docs/auditoria-achados.md) | os achados das auditorias e o que foi feito com cada um |

## Licença

[MIT](LICENSE). Os motores (Claude Code, Codex e Antigravity) são de seus fabricantes, usados sem modificação, cada um com a conta e os termos de quem o usa.
