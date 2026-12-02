# Motores: Claude Code, Codex e Antigravity

Para quem vai mexer nos drivers (`apps/server/src/motor*.ts`), na configuração gerenciada de um motor (`configuracao-*.ts`), no catálogo, no ambiente que o motor recebe ou na versão de um motor no `Dockerfile`. As invariantes que valem para qualquer tarefa estão no [`AGENTS.md`](../AGENTS.md); aqui fica o que é só desta área e o texto completo das regras que lá aparecem resumidas.

Trocar a versão de um motor pede conferir, com o binário novo, o que cada regra abaixo diz ter sido medido: os esforços do catálogo, o que o gancho recebe nos campos de caminho (em [`aprovacoes.md`](aprovacoes.md)), a saída da caixa de areia do Codex e os nomes das ferramentas do Antigravity. Depois, o runbook de motor real (`.claude/skills/verificar/SKILL.md`).

## Binários e chamada

- **Motores dos bots**: os binários do Claude Code, do Codex e do Antigravity, sem modificação, cada um em versão fixada no `Dockerfile`. O Antigravity não é pacote do npm: o binário vem do endereço da versão, com o SHA-512 de cada arquitetura conferido no build, e trocar de versão é trocar o endereço e as duas somas juntos. Cada bot roda no motor gravado nele (`despacharPorMotor`, em `motor.ts`). O login da assinatura é feito no servidor pelo fluxo da própria CLI do motor, e o awikabot nunca o recebe, guarda nem repassa. A chave de API, se a pessoa a escolher para um motor, entra pelo app (ver "Acesso de cada motor").
- **Chamada do motor** (`apps/server/src/motor-claude-code.ts`): o texto da pessoa vai pela entrada padrão e toda opção vai na forma `--nome=valor`. Nunca passar valor vindo do app como argumento solto. O motor sempre roda com `--setting-sources=user`: o que estiver em `.claude/` ou `.mcp.json` na pasta do bot não é lido como configuração. No Linux, o Claude Code roda num grupo de processos próprio: parar manda SIGTERM a ele, e o que não sai em `PRAZO_DA_PARADA_MS` é morto com o grupo inteiro, como no Codex e no Antigravity; o que ele deixou para trás numa parada vai junto, e a saída presa por um processo que sobrou é fechada para o turno terminar. No Windows não há pedido de parada, e a árvore vai de uma vez (`taskkill /t /f`). O Codex (`motor-codex.ts`) roda como `codex app-server`, um processo por turno, e o texto da pessoa vai no corpo de uma mensagem JSON-RPC, nunca na linha de comando. O Antigravity (`motor-antigravity.ts`) roda como `agy acp`, também um processo por turno e também com o texto no corpo de uma mensagem.
- **O motor não herda o ambiente do servidor**: `ambienteDoMotor`, em `env.ts`, passa só uma lista de nomes (sistema, idioma, proxy) e os prefixos do motor do turno: `ANTHROPIC_*` e `CLAUDE_*` ao Claude Code, `CODEX_*` e `OPENAI_*` ao Codex, `GEMINI_*`, `GOOGLE_*` e `AGY_*` ao Antigravity. Segredo novo no ambiente do servidor não chega aos bots sem entrar nessa lista, com teste em `env.test.ts`.

## Catálogo

- **Catálogo de motores num lugar só**: `apps/server/src/catalogo.ts`, entregue em `GET /v1/catalogo`. A lista de modelos sugere e não bloqueia: um modelo fora dela vale se passar no formato. O motor e o esforço só valem se estiverem no catálogo, e o motor de um bot é gravado na criação e nunca muda: a sessão da conversa é dele. Os esforços são os que o binário fixado na imagem aceita em `--effort`; trocar a versão do motor é conferir essa lista. As listas dos dois apps seguem a mesma regra (`catalogo.ts` no celular, `catalogo.rs` no desktop), e sem catálogo, num servidor anterior a ele, o formulário fica com "Auto", "Outro" e o motor padrão. Um motor só fica `pronto` depois de passar no runbook de motor real no Pi; antes disso, só um servidor que o põe em `AWIKA_MOTORES_EM_PROVA` cria bot nele, e os apps não o oferecem.

## Acesso de cada motor

- **Acesso de cada motor: assinatura ou chave de API**: cada motor de agente roda pela assinatura, com o login da CLI feito no servidor, ou por uma chave de API que a pessoa guarda pelo app. Vale para todos os bots do motor e para o juiz. As rotas ficam em `/v1/motores` (`app.ts`), e a guarda em `acessos.ts`. `comAcesso`, em `motor.ts`, põe em cada pedido o ajuste do ambiente, e os três drivers o aplicam turno a turno (`ajustarAmbiente`).
  - **A chave entra e não sai:** nenhuma resposta a devolve, nem mensagem de erro, nem log. Ela fica em `<AWIKA_DADOS>/acessos`, com permissão só do dono, fora do banco e do backup; depois de uma restauração, os motores voltam à assinatura e a chave é guardada de novo. O formato é o de `EsquemaChaveDoMotor`: caracteres visíveis do ASCII, sem espaço.
  - **Como chega ao motor:** no Claude Code e no Antigravity, por `ANTHROPIC_API_KEY` e `GEMINI_API_KEY`. Com a assinatura escolhida, a variável sai do ambiente, mesmo que o servidor a tenha recebido na partida. Sem escolha nenhuma, o motor roda com o ambiente da partida, como antes da escolha existir.
  - **O Codex usa outra pasta:** o `app-server` dele não lê a chave do ambiente, e o login por chave na pasta de sempre apagaria o da conta (medido no 0.172.0). Com chave, ele roda com `CODEX_HOME` em `acessos/codex`, onde o próprio `codex login --with-api-key` grava o login, com a chave pela entrada padrão. As conversas do Codex ficam na pasta de cada acesso, com os índices dele em SQLite: trocar o acesso esquece as sessões dos bots do Codex (`esquecerSessoesDoMotor`), que começam conversa nova com o modelo, e a troca é recusada com `motor_em_uso` enquanto um bot dele responde. Mudou a versão do Codex, confere-se de novo que o `app-server` ignora a chave do ambiente.
  - **O login da assinatura não é lido:** a lista diz só se ele existe (`.claude/.credentials.json`; os tokens no `auth.json` do Codex). O do Antigravity o servidor não sabe conferir.
  - **No desktop, a tela "Motores":** a lógica fica em `crates/cliente/src/motores.rs`, sem GPUI. A chave é digitada num campo mascarado (`CampoDeTexto::mascarado`, em `campo.rs`), que desenha um "•" por caractere, não copia nem recorta e entrega ao sistema só máscaras. Ela não passa por rascunho, guarda nem preferência, e sai do campo quando o servidor a aceita. A regra do formato existe no esquema e à mão em `chave_do_motor.rs`, e os dois testam contra a mesma tabela, `packages/core/casos/chave-do-motor.json`: mudar a regra é mudar o esquema, a tabela e o lado em Rust.

## Codex

- **Codex: a trava é o pedido de aprovação, não o gancho**: o gancho do Codex deixa passar quando quebra; o pedido de aprovação do `app-server` sem resposta, não.

  O driver repassa cada pedido de comando e de edição ao servidor pelo mesmo caminho do gancho (`executarGancho`), com a mesma política e o mesmo cartão, e responde só `accept` ou `decline`: nunca para a sessão, nunca uma regra nova, nunca uma pasta inteira (`grantRoot`). O que não é pedido conhecido é recusado.

  Um item que age sem pedido aceito (comando ou edição que termina sem aprovação, com sucesso ou com erro, busca na web, conector, servidor MCP, subagente, imagem fora da pasta) corta o turno na hora: o processo morre e a resposta fica como falha. Só não corta o item recusado e a tentativa que a caixa de areia não deixou começar, reconhecida pela saída exata do bwrap (`SAIDA_DA_CAIXA_QUE_NAO_SOBE`, medida no 0.172.0). O turno cortado não deixa sessão: o que agiu sem pedido pode estar nela, e o turno seguinte começa uma conversa nova.

  Na partida, o driver roda um comando na caixa de areia pelo `codex sandbox` (`conferirCaixaDeAreia`): o Codex só fica ligado se ela não deixa o comando começar e diz isso com aquela mesma saída. Se ela sobe, como fora do contêiner, num Mac ou num Windows, os comandos que só leem rodariam sem pedido; nesse caso, e em qualquer outro desfecho, o Codex fica desligado, e todo turno dele falha sem subir o processo.

  A configuração (`configuracao-codex.ts`) fixa a caixa de areia só de leitura, a aprovação `on-request` pela pessoa, a busca na web e os recursos que agem sem pedido desligados; na imagem ela mora em `/etc/codex` (`managed_config.toml` e `requirements.toml`), e o servidor recusa subir se os arquivos não forem exatamente os esperados. Fora da imagem, vai em opções `--config=`.

  Mudou a versão do Codex, confere-se a configuração com `codex app-server --print-startup-config`, mede-se de novo aquela saída na imagem e roda-se o runbook com ele.

## Antigravity

- **Antigravity: a sessão abre fora da pasta do bot, e o servidor repõe a configuração a cada turno**: o Antigravity não tem lugar gerenciado, fora do alcance do bot, e lê como configuração o `.agents/` da pasta em que a sessão abre. Por isso a sessão abre numa pasta do servidor, `<AWIKA_DADOS>/antigravity/<bot>`, que o driver esvazia antes de cada turno e recusa dentro de um repositório Git; a pasta do bot fica fora dela, e toda leitura, gravação e comando chega ao driver como pedido de permissão, com o caminho completo.

  O driver repassa cada pedido ao servidor pelo caminho do gancho (`consultarServidor`), com a mesma política e o mesmo cartão, e responde só "uma vez": nunca a opção que vale para a sessão.

  Antes de cada turno, `configuracao-antigravity.ts` repõe em `~/.gemini` o gancho `PreToolUse`, a lista vazia de servidores MCP e os ajustes que pedem aprovação, e recusa o turno se houver plugin: o Antigravity só lê a configuração no começo do turno, então o que um comando aprovado trocar não vale no turno em curso e é desfeito antes do seguinte.

  O gancho (`gancho-antigravity`) nega tudo o que não está em `FERRAMENTAS_COM_PEDIDO`: a busca na web, os subagentes e os agendamentos, que sem ele rodam sem pedido, e o que uma versão nova trouxer.

  Uma ferramenta que termina sem pedido aceito, bem ou com erro, corta o turno (`agiuSemPedido`, em `motor-antigravity.ts`); só não corta a que o driver negou e a que o gancho negou antes de rodar, que não é de ler, gravar nem rodar comando. O turno cortado não deixa sessão: o que agiu sem pedido pode estar na conversa, e o turno seguinte começa uma nova, como no Codex.

  Os nomes das ferramentas são os do `agy` fixado na imagem, não os da documentação: mudou a versão, levantam-se os nomes de novo e roda-se o runbook com ele.
- **No Antigravity, o cartão mostra o comando como ele roda**: o `agy` não tem argumento de pasta no comando de terminal, que partiria da pasta da sessão. O gancho reescreve a linha para `cd '<pasta do bot>' && <linha>`, e o pedido de permissão chega ao driver com a linha original; o driver refaz a mesma conta antes de consultar o servidor. As duas pontas usam `comandoNaPastaDoBot`, e só ela: mexer na linha num lugar só faz a pessoa aprovar um comando e rodar outro.

## Testes dos drivers

- **Teste de motor não espera pelo relógio**: nos testes dos drivers (`motor-codex.test.ts`, `motor-antigravity.test.ts`), a parada sai quando o primeiro trecho chega, ou antes de qualquer trecho, e o texto final é comparado com os trechos que o teste viu. No do juiz (`juiz.test.ts`), a parada que o prazo manda só segue depois do primeiro trecho do turno, e o registro do motor de mentira é lido depois de o turno do juiz terminar. Tempo fixo antes de parar reprova o teste num computador lento sem o driver ter errado.
