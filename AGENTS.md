# awikabot

Gerenciador de bots: um servidor mantém agentes de IA rodando e apps de iOS e Android servem para conversar com eles e aprovar ações. Um app de desktop faz o mesmo: no Windows tem instalador assinado e publicado, desde a versão 0.1.0; no Mac, o pacote é montado na CI, sem a assinatura da Apple, só para teste. O plano, as premissas e o resultado de cada etapa estão em `PLANO.md`. Licença MIT.

Este arquivo entra inteiro em todo turno, então traz só o que vale para qualquer tarefa. A regra completa de cada área está em `docs/`: antes de mexer numa área, leia o doc dela, pelo índice abaixo.

## Estrutura

```text
apps/server     servidor Node 24 (Hono, SQLite embutido); roda em contêiner, com o motor na imagem
apps/mobile     app Expo (iOS e Android)
apps/desktop    app de desktop em Rust com GPUI; workspace Cargo, fora do pnpm
packages/core   contratos e validação compartilhados (zod), sem framework
deploy/         compose do servidor e scripts de backup e restauração
docs/           regras de cada área, mapa de fluxos, decisões que fogem do padrão e limitações
scripts/        runbook de verificação em forma de comando, as provas visuais do desktop e o desenho do ícone
spike/          provas descartáveis; não é código do produto
```

## Stack e pegadinhas

- **pnpm 12** com `nodeLinker: hoisted`. A versão exata está em `packageManager`. Nunca rodar `npm install` aqui.
- **Node 24** (`.nvmrc`), o mesmo na CI e na imagem.
- **`packages/core` exporta TypeScript de origem**, sem build. O servidor é empacotado pelo esbuild num arquivo só; o app, pelo Metro.
- **Importações relativas sem extensão**: a resolução é a de bundler em todo o repositório.
- **Uma única versão de React**: declarada no `catalog` do `pnpm-workspace.yaml`, com `react-dom` preso em `overrides`. Conferir com `pnpm why react -r` a cada upgrade do Expo SDK.
- **ESLint 9**: o `eslint-config-expo` 58 não roda no 10.
- **Dependências do app**: instalar com `pnpm exec expo install <pacote> --pnpm`, de dentro de `apps/mobile`, para pegar a versão do SDK.
- **Motores dos bots**: os binários do Claude Code, do Codex e do Antigravity, sem modificação, cada um em versão fixada no `Dockerfile`. Cada bot roda no motor gravado nele (`despacharPorMotor`, em `motor.ts`). O login da assinatura é feito no servidor pela CLI do motor e nunca sai de lá; a chave de API, se escolhida, entra pelo app (`docs/motores.md`).
- **Chamada do motor** (`apps/server/src/motor-claude-code.ts`): o texto da pessoa vai pela entrada padrão, ou no corpo de uma mensagem no Codex e no Antigravity, nunca na linha de comando. Toda opção vai na forma `--nome=valor`: nunca passar valor vindo do app como argumento solto. O Claude Code sempre roda com `--setting-sources=user`. A parada e o processo de cada motor estão em `docs/motores.md`.
- **Banco**: `node:sqlite`, síncrono, num arquivo em `AWIKA_DADOS`. Migrações em `apps/server/src/banco.ts`, numeradas pela posição na lista; nunca editar uma já publicada. Banco de esquema mais novo que o servidor, ou a que falta tabela ou índice, não sobe (`docs/servidor.md`).
- **Motor simulado** (`AWIKA_MOTOR=simulado`): só para teste e para o `pnpm verificar`. Em produção ele derruba a partida.
- **Desktop em Rust**: `apps/desktop` tem o próprio `Cargo.toml`, `Cargo.lock` e `rust-toolchain.toml`; o pnpm não enxerga essa pasta. A GPUI vem do repositório do Zed, fixada num commit (`docs/desktop.md`).
- **Cargo em worktree**. Use os comandos `pnpm desktop:*` da raiz. Para chamar o Cargo diretamente, entre em `apps/desktop` e use o `target` do próprio checkout. Só `--manifest-path` perde a configuração local. Consulte `docs/desktop.md` antes de limpar o cache.
- **Comandos do servidor**: `node dist/server.mjs servir | parear | dispositivos | revogar <id> | revogar-todos | desligar-rotinas | backup <arquivo> | conferir-banco <arquivo> | saude | julgar [--motor=<id>] [--modelo=<m>] [--esforco=<e>] | configuracao-do-motor | configuracao-do-codex <configuracao|requisitos>`. O que cada um faz está em `docs/servidor.md`. O `julgar` gasta uso da conta do motor.

## Comandos (da raiz)

| Comando | O que faz |
|---|---|
| `pnpm install --frozen-lockfile` | instala com o lockfile congelado |
| `pnpm server` | servidor em modo de desenvolvimento |
| `pnpm server:build` | empacota o servidor em `apps/server/dist/server.mjs` |
| `pnpm mobile` | inicia o Expo |
| `pnpm lint`, `pnpm typecheck`, `pnpm test` | suíte de todos os workspaces |
| `pnpm verificar` | sobe o build de produção do servidor e percorre os fluxos do mapa |
| `pnpm --filter @awikabot/core contrato` | gera de novo o contrato em Rust do app de desktop |

Do desktop, também na raiz, use `pnpm desktop:build`, `pnpm desktop:run`, `pnpm desktop:check`, `pnpm desktop:fmt` e `pnpm desktop:clippy`. O `pnpm desktop:test` inclui o build do servidor. No Windows, `pnpm desktop:cache` só mostra candidatos. A remoção exige `-Limpar` e preserva o incremental.

Os scripts de pacote, de QA no Sandbox e de release do desktop estão em `docs/desktop.md`, e o roteiro de release, etapa por etapa, em `docs/release-desktop.md`.

Todo workspace declara `lint`, `typecheck` e `test`: `pnpm -r` pula em silêncio quem não declara.

## Onde está a regra de cada área

| Vai mexer em | Leia antes |
|---|---|
| `apps/server`: rotas, banco, turnos, fluxo de eventos, ambiente, saúde, comandos, `Dockerfile` e compose | `docs/servidor.md` |
| política de ferramentas, gancho, decisor e juiz, histórico e lista de pedidos de aprovação | `docs/aprovacoes.md` |
| drivers dos motores, catálogo, configuração gerenciada, ambiente do motor, versão de um motor | `docs/motores.md` |
| aviso push, no servidor ou no celular | `docs/aviso-push.md` |
| `deploy/`: backup, backup diário e restauração | `docs/backup-e-restauracao.md` |
| túnel da Cloudflare | `docs/tunel.md` |
| `apps/mobile` | `docs/celular.md` |
| `apps/desktop`: cliente, sessão, janela, campo de texto, conversa, cartão, tema, ícone, e a lista dos comandos | `docs/desktop.md` |
| quadro de tarefas, templates e rotinas no desktop | `docs/desktop-quadro.md` |
| bandeja do Windows, barra de menus do macOS, abrir com o sistema, segunda abertura do app | `docs/desktop-bandeja.md` |
| rascunhos do desktop, na memória e no disco | `docs/desktop-rascunhos.md` |
| atualização do desktop: consulta, download, assinatura, troca do app | `docs/desktop-atualizador.md` |
| executável de distribuição, instalador, desinstalador, assinatura, licenças e dependências do desktop, QA no Sandbox | `docs/desktop-instalador-e-qa.md` |
| pacote do macOS (`empacotar.sh`, `.dmg`, `Info.plist`) | `docs/desktop-pacote-macos.md` |
| release do desktop: scripts, evidências, rascunho, aprovação | `docs/release-desktop.md` |
| dizer que algo funciona, foi visto ou está coberto; abrir ou fechar uma limitação | `docs/limitacoes.md` |
| fluxo novo ou mudado; decisão que foge do padrão | `docs/fluxos.md`; `docs/decisoes.md` |

Regra nova de uma área entra no doc da área, não aqui. Aqui só entra o que vale para qualquer tarefa, em até três linhas e com o arquivo de referência. Os itens abaixo que citam um doc são o resumo da regra: o texto completo está no doc, e, se os dois divergirem, vale o doc e conserta-se o resumo.

## Convenções e invariantes

### Contrato e repositório

- **Contrato no core**: toda mensagem entre servidor e app tem esquema em `packages/core`, usado dos dois lados. Limites, regex e enums nunca são redeclarados fora dele. O servidor tem teste que confere a resposta contra o esquema.
- **Contrato em Rust é gerado**: `apps/desktop/crates/cliente/src/contrato.rs` sai de `packages/core/src/contrato-rust.ts` e não se edita à mão. O teste do `core` falha enquanto o arquivo estiver para trás; esquema novo entra na lista desse gerador.
- **Regra repetida nos dois apps testa contra a mesma tabela**: o formulário de bot (`packages/core/casos/bot-entrada.json`) e o endereço do servidor (`packages/core/casos/endereco-servidor.json`) têm um lado no celular e outro no desktop; a tarefa, o template, a rotina e o acesso repetem a mesma ideia entre esquema e desktop (`tarefa-entrada.json`, `template-entrada.json`, `rotina-entrada.json`, `chave-do-motor.json`). Mudar a regra é mudar a tabela e os dois lados e, nos formulários, também o esquema do contrato (`docs/celular.md`, `docs/desktop.md`, `docs/desktop-quadro.md`).
- **Cor do bot: seis nomes no contrato, o tom em cada app**: `CORES_DE_BOT` fica no core, a resposta traz a cor como texto para não quebrar apps antigos, e a edição só manda a cor quando ela muda (`docs/desktop.md`).
- **Cliente dos apps testado contra o servidor de verdade**: rota ou evento novo que um app consome ganha um caso em `apps/server/src/contrato-app.test.ts`, para o celular, e em `apps/desktop/crates/cliente/tests/contrato.rs`, para o desktop. No desktop, o que não é desenho fica em `crates/cliente`, sem GPUI (`docs/celular.md`, `docs/desktop.md`).
- **Lógica de tela em helper puro** (`apps/mobile/src/lib`), testado com o mesmo runner do servidor.
- **Fim de linha LF** em todo o repositório (`.gitattributes`).

### Segredos e publicação

O awikabot é um projeto pessoal, em desenvolvimento, com repositório público. Não use dados, contas, credenciais ou infraestrutura de trabalho para desenvolver, testar ou demonstrar o projeto. Use uma instância separada, contas de teste e dados fictícios.

- **Segredos fora do Git e do banco**: nunca adicione ao Git, nem mesmo em branches temporárias, `.env` reais, tokens OAuth, chaves de API ou SSH, certificados privados, arquivos de sessão, bancos, backups ou logs reais. `.env*` é ignorado, e também `deploy/compose.prova.yaml`, o compose do ensaio de um motor em prova, que só aponta para a chave guardada em `deploy/.env` (`gitignore.test.ts` pergunta ao próprio Git); `.gitignore` não protege arquivos já rastreados.
- **Sem dados sensíveis ou internos em público**: não publique tokens, senhas, IPs, hostnames, domínios privados, URLs de túneis, nomes de usuários ou de contas, caminhos locais identificáveis nem detalhes de infraestrutura pessoal ou institucional. A regra vale para código, mensagens de commit, documentação, exemplos, screenshots, issues, PRs, releases e artefatos de CI. Se houver dúvida sobre um dado, não publique: substitua por um exemplo fictício ou peça revisão.
- **Revisão e varredura no Git**: antes de commitar, revise o diff preparado e rode o scanner de segredos (Gitleaks). Antes do push, revise também todos os commits que sairão do computador e use o gancho normal de pre-push. Mantenha o Push Protection como segunda barreira: ele ajuda com tokens conhecidos, mas não substitui revisar prints, endereços e dados internos.
- **Se um segredo for publicado**: revogue ou rotacione a credencial imediatamente e avise o mantenedor sem reproduzir o valor. Apagar o arquivo em um novo commit não remove o segredo do histórico.
- **Publicação por agentes**: peça autorização explícita antes de fazer push ou abrir um PR. A autorização não dispensa a revisão dos commits nem a varredura de segredos.
- **Do termIAX, só o visual**: o tema escuro do desktop repete os valores dele (`apps/desktop/crates/app/src/tema.rs`). Nenhum arquivo nem trecho de código do termIAX entra neste repositório, que é público (`docs/desktop.md`).
- **A `main` só recebe PR com a CI aprovada**: o GitHub protege a `main` e exige os três jobs da CI, `suite`, `desktop (windows-latest)` e `desktop (macos-latest)`, antes de qualquer merge. Vale também para administradores, e push direto na `main` é recusado: toda mudança entra por branch e PR. Não exige revisão nem branch atualizado. A proteção guarda o nome de cada job: quem renomear ou tirar um job de `.github/workflows/ci.yml` atualiza a proteção no mesmo passo, ou todo PR fica preso à espera de uma verificação que não vem. O merge automático do GitHub está ligado no repositório e só pode ser armado enquanto uma verificação exigida ainda roda; com tudo aprovado, o merge é feito direto.
- **Tornar um release público é do titular**: agente roda `aprovar.ps1` só com `-Ensaio`. Criar o rascunho também envia arquivos ao GitHub e pede autorização explícita, como um push (`docs/release-desktop.md`).
- **Assinatura só à mão**: a chave do certificado nunca vai para a CI nem para o repositório, e o `empacotar.ps1` recebe só a impressão digital. Pacote sem assinatura serve para o QA, nunca para publicar (`docs/desktop-instalador-e-qa.md`).
- **Pacote público sem rastro da máquina**: o executável que vai ser distribuído sai de `apps/desktop/distribuicao/windows/compilar.ps1`, e o pacote do macOS, de `apps/desktop/distribuicao/macos/empacotar.sh`; nunca de um `cargo build` comum, que grava nele o nome de usuário de quem compilou (`docs/desktop-instalador-e-qa.md`, `docs/desktop-pacote-macos.md`).
- **Contexto do build sem ambiente nem credencial**: o `.dockerignore` deixa de fora `.env` e variantes, chaves, certificados e o login dos motores (`contexto-docker.test.ts`). Mudou o `.dockerignore` ou o que o `Dockerfile` copia, roda-se o ensaio do marcador do runbook (`docs/servidor.md`).

### Servidor: ambiente e acesso

- **Ambiente validado na partida**: só `apps/server/src/env.ts` interpreta variáveis de ambiente; o `main.ts` entrega `process.env` a ele e mais ninguém o lê. Configuração inválida derruba o processo antes de atender pedidos, e a mensagem cita só o nome da variável, nunca o valor.
- **O motor não herda o ambiente do servidor**: `ambienteDoMotor`, em `env.ts`, passa só uma lista de nomes e os prefixos do motor do turno. Segredo novo no ambiente do servidor não chega aos bots sem entrar nessa lista, com teste em `env.test.ts` (`docs/motores.md`).
- **Acesso de cada motor e de cada bot: assinatura ou chave de API**: rotas em `/v1/motores` e campo `bots.acesso`, guarda em `<AWIKA_DADOS>/acessos` fora do banco e do backup (`acessos.ts`). Bot na chave sem chave guardada falha, nunca cai para a assinatura; nenhuma resposta, erro ou log devolve a chave (`docs/motores.md`).
- **Templates e esteira de tarefas**: recursos `/v1/templates`, `/v1/ambientes`, `/v1/tarefas` e `/v1/esteira` (`templates.ts`, `ambientes.ts`, `tarefas.ts`, `esteira.ts`). Cada bot roda um turno por vez (conversa ou tarefa), cada ambiente roda uma tarefa por vez na pasta `trabalho/amb-<id>`, e na partida a fila espera `POST /v1/esteira/retomar` se houver tarefa pronta (`docs/servidor.md`).
- **Rotinas criam tarefa, não rodam turno**: `/v1/rotinas` (`rotinas.ts`, `agenda.ts`, `horario.ts`). Nascem desligadas e só a pessoa liga; o disparo cria a tarefa em Pronta e a esteira faz o resto. A agenda é o único relógio: a fila continua sem relógio (`docs/servidor.md`).
- **Loopback por padrão**: o servidor ouve em `127.0.0.1` se nada for dito. Só a imagem abre para a rede do contêiner, e o compose publica a porta só em loopback. Acesso de fora entra por túnel.
- **Porta do gancho só em loopback** (`AWIKA_PORTA_GANCHO`): nunca publicar no compose nem passar pelo túnel.
- **O túnel só alcança a porta da API**: uma rota só, para `server:8790`, e o token em `deploy/.env`, fora do Git (`docs/tunel.md`, `docs/servidor.md`).
- **Contêiner sem privilégios**: usuário sem root, `cap_drop: ALL`, `no-new-privileges`, sistema de arquivos somente leitura fora do volume, rede própria com sub-rede declarada.
- **Token só na resposta do pareamento**: o banco guarda o hash do token e do código. Nenhuma rota devolve token, e nada o escreve em log.
- **Tudo em `/v1` exige token**, menos `POST /v1/parear`. Rota nova entra abaixo do middleware de autenticação em `apps/server/src/app.ts`, e o teste que lista as rotas protegidas ganha a linha dela.
- **Pareamento com trava por origem**: cinco códigos errados de uma origem bloqueiam o pareamento dela por dez minutos, e mil erros no servidor inteiro bloqueiam todas (`LimitadorDeTentativas`, em `dispositivos.ts`). O `CF-Connecting-IP` só merece confiança porque o servidor só se alcança pelo túnel e por loopback (`docs/servidor.md`).
- **Revogação corta o fluxo na hora**: o fluxo de eventos confere o aparelho antes de cada evento, direto no banco, então vale também para o comando `revogar`.
- **`/healthz` só diz o estado**: sem token, a resposta é `{ "status": "ok" }`. Versão e protocolo saem só na resposta do pareamento.
- **401 só derruba a sessão que fez o pedido**: no celular e no desktop, cada pedido guarda a sessão que o fez, e ela só é desfeita se ainda for a atual e se quem recusou o token foi o servidor (no celular, o 401 com o código `nao_autenticado`). Um 401 de proxy ou túnel, um erro de rede e o servidor fora do ar nunca deslogam (`docs/celular.md`, `docs/desktop.md`).
- **Sessão do desktop no cofre do sistema**: o token fica no Gerenciador de Credenciais do Windows ou nas Chaves do macOS (`cofre_do_sistema.rs`), nunca num arquivo. Ao sair, o cofre é esvaziado antes de qualquer outra coisa, e desinstalar não deixa credencial (`docs/desktop.md`, `docs/desktop-instalador-e-qa.md`).
- **Endereço do servidor no app**: `https://` sempre, menos `localhost` e endereços de rede privada, que aceitam `http://` (`endereco-servidor.ts` no celular, `endereco.rs` no desktop; `docs/celular.md`).

### Aprovação

- **O motor pede, a pessoa aprova**: a decisão de uma aprovação só entra por `POST /v1/aprovacoes/:id`, com token de aparelho. O token do turno, que o gancho usa, nunca aprova nada.
- **Decisor decide pergunta, nunca aprovação**: `apps/server/src/decisao.ts` confere toda resposta contra o esquema da pergunta; fora dele, ilegível, atrasada ou de um decisor que falhou, a pergunta sobe um degrau, e sem decisão vai à pessoa. Nenhuma dessas vira "sim". O turno do juiz (`juiz.ts`) roda sem ferramentas; o do bot revisor no Claude Code lê só a pasta do ambiente (`docs/aprovacoes.md`).
- **Política de ferramentas num lugar só**: `apps/server/src/politica.ts`. Ferramenta nova ou desconhecida vai para a pessoa; só entra na lista de leitura com teste em `politica.test.ts`. O turno de um decisor tem regra própria (`avaliarFerramentaDoDecisor`): só a `StructuredOutput` passa, mais a leitura dentro da pasta do ambiente no bot revisor, e todo o resto é negado sem cartão.
- **Gravação presa à pasta do bot**: a pasta de trabalho do turno é a do bot na conversa e a do ambiente na tarefa, e a regra vale para a que o turno tem. `Write`, `Edit`, `MultiEdit` e `NotebookEdit` fora da pasta de trabalho são negadas sem cartão, e também dentro dela em `.claude/`, `.mcp.json`, `.codex/` e `.agents/` (com `.agent/`, `_agents/` e `_agent/`), que um motor leria como configuração. O cartão de gravação mostra o conteúdo, não só o nome do arquivo.
- **O cartão mostra a ação inteira, ou ela não é perguntada**: o resumo nunca é cortado, e o que não cabe em `LIMITES.resumoAprovacao` caracteres é negado sem cartão (`avaliarFerramenta`, em `politica.ts`). Aumentar o limite é mudar o contrato (`docs/aprovacoes.md`).
- **O caminho vale como o motor o lê**: caminho e padrão que começam com `~` são negados sem cartão, e o caminho tem de ficar na pasta lido com e sem os espaços das pontas. Mudou a versão do Claude Code, confere-se de novo o que o gancho recebe (`docs/aprovacoes.md`).
- **Gancho fora do alcance do bot**: na imagem (`AWIKA_GANCHO=gerenciado`), o gancho mora em `/etc/claude-code/managed-settings.json`, gerado no build, com `allowManagedHooksOnly`. O servidor recusa subir se o arquivo não for exatamente o esperado. Fora da imagem, o gancho vai pela opção `--settings`.
- **Gancho que falha nega**: sem servidor, sem configuração, com resposta ilegível ou sem resposta dentro do prazo do próprio gancho, a ação não roda. O prazo do gancho (`PRAZO_DO_PEDIDO_MS`) fica abaixo do que o motor dá a ele: um gancho cortado pelo motor não bloqueia a ferramenta.
- **Codex: a trava é o pedido de aprovação, não o gancho**: o driver (`motor-codex.ts`) repassa cada pedido ao servidor e responde só `accept` ou `decline`. Item que age sem pedido aceito corta o turno, e o turno cortado não deixa sessão. O Codex só fica ligado onde a caixa de areia não deixa o comando começar (`conferirCaixaDeAreia`). Mudou a versão do Codex, segue-se `docs/motores.md`.
- **Antigravity: a sessão abre fora da pasta do bot, e o servidor repõe a configuração a cada turno** (`motor-antigravity.ts`, `configuracao-antigravity.ts`): o driver responde só "uma vez", e ferramenta que termina sem pedido aceito corta o turno. O cartão mostra o comando como ele roda: as duas pontas usam `comandoNaPastaDoBot`, e só ela. Mudou a versão do `agy`, segue-se `docs/motores.md`.
- **Catálogo de motores num lugar só**: `apps/server/src/catalogo.ts`, entregue em `GET /v1/catalogo`. O motor de um bot é gravado na criação e nunca muda. Um motor só fica `pronto` depois de passar no runbook de motor real no Pi (`docs/motores.md`).
- **Aviso nunca leva o conteúdo do pedido nem da tarefa**: o aviso push leva só "<bot> pede aprovação" e o id do bot, ou "<bot> espera a sua revisão" e os ids do bot e da tarefa (`aviso.ts`), e o aviso do sistema, no desktop, só diz qual bot espera. Quem decide lê o pedido inteiro no cartão, e só os botões dele aprovam ou negam (`docs/aviso-push.md`, `docs/desktop.md`).
- **A lista do que espera a pessoa é leitura, e só leva ids**: `GET /v1/pendencias` (`pendencias.ts`) junta pedidos, esteira parada, Revisão que parou na pessoa e Falhou, sem resumo nem título, e não decide nada. A regra de quando uma tarefa espera a pessoa é `pendenciaDaTarefa`, do core, com tabela de casos (`docs/servidor.md`).

### Banco, turnos e backup

- **Gravações que só valem juntas entram numa transação**: `emTransacao`, em `banco.ts`. O pareamento gasta o código e grava o aparelho numa gravação só, e o token só sai depois dela (`docs/servidor.md`).
- **Queda não apaga o que já chegou**: o texto de uma resposta em andamento vai para o banco no máximo um segundo depois de chegar (`marcarGravacao`, em `apps/server/src/turnos.ts`). Na partida, todo turno que ficou pela metade vira `falhou`, toda tarefa em Rodando vira Falhou (`interrompida`), todo pedido pendente expira e todo horário de rotina que passou vira `perdida`; nada volta a rodar sozinho (`docs/servidor.md`).
- **Backup nunca escreve por cima e nunca leva o login**: o comando `backup` recusa um destino que já existe. O `deploy/backup.sh` junta o banco, as pastas dos bots e dos ambientes (`trabalho/amb-<id>`) e as conversas dos motores (`claude/projects` e `codex/sessions`); `claude/.credentials.json`, `codex/auth.json` e a pasta `acessos/`, com as chaves de API, ficam de fora.
- **Restaurar revoga todos os aparelhos e desliga as rotinas**: o `restaurar.sh` roda `revogar-todos` e `desligar-rotinas` sobre o banco extraído, antes de ele ir para o lugar. Quem restaura um banco à mão roda os dois antes de subir o servidor (`docs/backup-e-restauracao.md`).
- **Do backup diário, só o cifrado sai do host**: a chave privada não mora no host nem neste computador, e o endereço do host, a conta, a chave SSH e os nomes das instâncias ficam fora do repositório (`docs/backup-e-restauracao.md`).

### Desktop: pacote, atualização e dados

- **Quadro de tarefas no desktop**: o estado, as regras de corrida e a aprovação de tarefa só na tarefa aberta ficam no cliente, sem GPUI (`lista_viva.rs`, `quadro.rs`, `formulario_tarefa.rs`, `rotinas.rs`), ligados à tela em `janela/quadro.rs`; tela por cima do quadro entra em `com_algo_por_cima`, no Esc e em `ao_responder_aviso`. A lista "Precisa de você" é calculada no app (`pendencias.rs`), e o clique nela e no aviso do sistema seguem `ir_ao_destino` (`docs/desktop-quadro.md`).
- **Instalador se confere no Sandbox, nunca neste computador**: `qa-sandbox.ps1` roda o roteiro numa máquina descartável. Os roteiros de dentro (`qa-sandbox-dentro.ps1` e `ver-atualizacao-dentro.ps1`) instalam o app e desligam a máquina no fim: nunca são chamados direto, nem para provar que a guarda deles recusa. Um Sandbox por vez (`docs/desktop-instalador-e-qa.md`).
- **A assinatura é a âncora da atualização**: consultar não baixa, baixar não instala, e nenhum texto vindo da rede vira parte de um endereço. Antes de instalar valem a assinatura, o nome do produto e a versão do pacote (`atualizacao.rs`, `confianca.rs`; `docs/desktop-atualizador.md`).
- **Rascunhos no disco só cifrados, e só da sessão que os escreveu**: `protecao_de_dados.rs` e `guarda_de_rascunhos.rs`. O "Desparear" e a recusa do token pelo servidor apagam o arquivo (`docs/desktop-rascunhos.md`).
- **Dependência do desktop passa por lista**: licença fora da lista de aceitas e vulnerabilidade param o pacote, e licença nova ou repositório Git novo como origem entram na lista por decisão, não por conveniência (`licencas-de-terceiros.mjs`, `deny.toml`; `docs/desktop-instalador-e-qa.md`).

## Verificação

- **Mapa de fluxos**: `docs/fluxos.md`. Fluxo novo entra lá, com o teste ou escrito como "sem cobertura".
- **Runbook**: `.claude/skills/verificar/SKILL.md`. Rodar `pnpm verificar` antes de dar por concluída uma mudança que altera comportamento visto pelo usuário, e antes de um commit autorizado. Relatar o que foi exercitado e o que não foi.
- **Carimbo no commit**: a mensagem leva o trailer `Verificado-por:` com o que rodou contra aquela árvore: `suite` (lint, build, typecheck e testes), `verificar` seguido dos fluxos (`verificar F0`), `desktop` (rustfmt, clippy e testes do workspace Cargo), ou `nenhum (motivo)`. Mais de um valor, separados por vírgula. O carimbo descreve o que rodou, nunca o que deveria ter rodado. Usar `git commit --trailer "Verificado-por: suite, verificar F0"`.
- **Gancho de pre-push**: examina as alterações e mensagens dos commits com [Gitleaks](https://github.com/gitleaks/gitleaks/releases) antes de publicar e cobra o carimbo de verificação. Instale o Gitleaks (8.30.1 validado) e ative o gancho uma vez por clone:

  ```sh
  git config core.hooksPath .githooks
  ```

  O gancho procura `gitleaks` no PATH. Para indicar um executável fora do PATH, use `git config --local verificacao.gitleaksPath "caminho-do-executável"`. Se a varredura falhar ou apontar um possível segredo, o push é recusado e o valor detectado é ocultado na saída.

  O modo do carimbo fica em `git config verificacao.gate`: `observar` (padrão, só avisa), `impor` (recusa o push) ou `off`. A varredura de segredos vale nos três modos.

## Memória e retomada

A memória do projeto fica no ai-memory, no escopo do `.ai-memory.toml`. Ao concluir uma tarefa que altera código, dados, produção ou release, gravar lá uma nota de retomada: o que foi feito, commits, estado, pendências e problemas com o contorno usado. Nunca segredos, URLs de conexão, dados pessoais, saída de terminal ou payloads.

## Limitações conhecidas

Estão em `docs/limitacoes.md`, por área. Limitação nova, ou uma que deixou de valer, é registrada lá.
