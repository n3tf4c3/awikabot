---
name: verificar
description: Runbook do awikabot para subir o servidor em build de produção, percorrer os fluxos do mapa (docs/fluxos.md), observar o resultado, encerrar e relatar. Usar antes de dar por concluída uma mudança que altera comportamento visto pelo usuário e antes de um commit autorizado.
---

# Verificar o awikabot

Typecheck, lint e teste de unidade passam com a funcionalidade quebrada. O que prova uma mudança é o servidor rodando e o fluxo percorrido. Rodar este runbook não autoriza commit, push nem deploy.

## Comando

Da raiz do repositório:

```sh
pnpm verificar
```

O comando faz os cinco passos e sai com código diferente de zero se algo falhar:

1. **Subir**: empacota o servidor (`apps/server/build.mjs`) e inicia `dist/server.mjs` em `127.0.0.1:8795`, com o motor simulado e um banco descartável numa pasta temporária. Outra porta: `AWIKA_VERIFICAR_PORTA`. Recusa começar se a porta já responde.
2. **Dirigir**: os fluxos F0 a F5, F8, F9, F10, F11, F12, O1 e O2 do mapa, pelo lado do servidor: saúde, pareamento com código gerado pelo comando `parear`, criar e editar um bot, um turno com resposta aos poucos, a parada de um turno, e a aprovação: ação aprovada, ação negada, leitura fora da pasta do bot, gravação fora da pasta e na configuração do motor, a ação que não cabe inteira no cartão, e o gancho sem servidor. Em seguida, a esteira (F8, abaixo). Depois mata o servidor no meio de um turno, sobe de novo com os mesmos dados e confere o histórico. Por fim, faz o backup com o servidor no ar e o restaura numa pasta nova, com um segundo servidor nas duas portas seguintes: confere o banco com `conferir-banco`, revoga os aparelhos com `revogar-todos` e desliga as rotinas com `desligar-rotinas`, como o `restaurar.sh`, confere que o token do backup é recusado, que as rotinas chegam desligadas e que um pareamento novo vê os mesmos bots, mensagens, ambientes e tarefas. Antes, confere que o `conferir-banco` recusa uma cópia de esquema mais novo e outra com mensagens de um bot que não existe, e que o `revogar-todos` não abre nem altera a de esquema mais novo.
3. **Observar**: status e corpo de cada resposta, e os eventos do fluxo `/v1/eventos`, contra o resultado esperado do mapa.
4. **Encerrar**: fecha o fluxo, derruba o processo, apaga o banco temporário e confere que a porta ficou livre.
5. **Relatar**: uma linha por verificação e a lista do que não foi verificado.

### A esteira (F8)

O servidor do comando sobe com `AWIKA_TURNOS_SIMULTANEOS=4`. Os passos, com o nome que sai na linha de cada um:

1. **criar ambiente e tarefa**: a tarefa nasce no Backlog, no ambiente e com o bot pedidos.
2. **tarefa movida para Pronta roda até o fim**: Concluída, com as quatro passagens (criada, pessoa, fila, turno completo), as duas mensagens da tentativa na página da tarefa e nenhuma mensagem nova na conversa do bot.
3. **duas tarefas do mesmo bot, pela prioridade**: com o bot numa conversa, as duas ficam em Pronta; parada a conversa, a de prioridade 3 começa antes da de prioridade 1, que tinha entrado na fila primeiro.
4. **pedido de aprovação de uma tarefa**: o pedido diz a tarefa e o bot, está em `GET /v1/aprovacoes`, e a tarefa conclui depois de aprovado.
5. **parar a tarefa**: `POST /v1/tarefas/:id/parar` leva a Falhou, com o desfecho `parada` e o texto que já tinha chegado; parar de novo é recusado.
6. A revisão, com um template de `revisao: juiz` e o juiz do motor simulado, que aprova a não ser que a descrição da tarefa traga a marca `!juiz <resposta>`: **revisão pelo juiz: entrega aprovada** (a tarefa passa por Revisão e vai a Concluída, com a nota do juiz na passagem); **revisão pelo juiz: reprovada duas vezes, para na pessoa, que aprova** (a segunda tentativa lê o comentário do juiz, a tarefa para em Revisão com `revisao_sem_acordo` e não roda de novo. A aprovação da primeira tentativa recebe 409 `entrega_desatualizada` e a da segunda conclui a tarefa); **revisão pelo juiz: resposta inválida vai à pessoa** (`!juiz invalida`: Revisão com `revisao_sem_decisao`, sem nova tentativa). Sobre as mesmas tarefas, **tentativas e gasto: a conta da tarefa cresce a cada tentativa e a cada revisão**: o motor simulado informa o mesmo gasto em todo turno completo, então a conta diz quantos turnos somou. A tarefa nova tem duração zero e custo e tokens nulos; a reprovada duas vezes soma 1 turno no fim da primeira tentativa, 3 no fim da segunda e 4 depois do segundo juiz, lidos nos eventos `tarefa_salva`, com a duração crescendo; a aprovação da pessoa não mexe na conta; a aprovada pelo juiz soma 2 turnos, a tarefa simples do passo 2 soma 1, e a tarefa parada do passo 5 tem duração e nenhum custo nem token.
7. **limite de turnos**: cinco tarefas longas, de cinco bots em cinco ambientes: quatro rodam, a quinta espera em Pronta e começa quando uma é parada.
8. **revisão por bot: lê o ambiente, nega escrita sem cartão, soma gasto e sobe resposta inválida à pessoa**: um template com `revisao: bot`, um bot revisor e o template Revisor em `revisorTemplateId` (que trava o `DELETE` do template Revisor com 409 `template_em_uso`); uma tarefa com `!revisor-ler dentro.txt` passa pelo gancho de leitura do ambiente e conclui com 2 turnos somados no gasto e 0 cartões; uma com `!revisor-gravar fora.txt` tem a escrita negada sem cartão; e uma com `!juiz invalida` para em Revisão à espera da pessoa com a nota própria do bot revisor (`NOTAS_SEM_DECISAO_BOT`).
9. **paginação de tarefas arquivadas por cursor**: cria e arquiva duas tarefas no Backlog (somando três arquivadas no ambiente), confere a primeira página com `limite=2` (`temMais: true`), a segunda página usando `antes=<arquivadaEm>-<id>` (`temMais: false`, sem repetição) e a recusa `400` para cursor inválido.
10. Na queda do F5, com uma tarefa rodando e outra em Pronta no mesmo ambiente: **a tarefa que rodava vira falha da tentativa** (Falhou, desfecho `interrompida`, com o texto guardado), **a tarefa que esperava o juiz passa a esperar a pessoa** (uma terceira tarefa, de outro bot, com `!juiz demora` na descrição, estava em Revisão com o juiz sem responder; depois da queda continua em Revisão, com `revisao_sem_decisao` e a passagem de causa `partida`), **nada volta sozinho** (a esteira está parada e a outra continua em Pronta um segundo depois) e **retomada, a esteira anda** (`POST /v1/esteira/retomar`, e a da fila conclui).

O F8 não cobre: a interação com o quadro no desktop (o comportamento dos apps durante o turno é coberto pelos testes de contrato, `contrato-app.test.ts` e `tests/contrato.rs`, e do teste de janela do desktop); os casos de borda da fila, que são de `esteira.test.ts` e `tarefas.test.ts`; a nova tentativa de uma tarefa que falhou; o `SIGTERM` com tarefa rodando; do gasto, o que um motor de verdade informa, a leitura do evento do Claude Code, o gasto do juiz que se perde e a migração, que são de `motor-claude-code.test.ts`, `esteira.test.ts`, `tarefas.test.ts` e `banco.test.ts`; da revisão, o juiz atrasado ou que falha, a revisão que espera vaga e o `SIGTERM` com o juiz decidindo, que são de `esteira.test.ts`; e, com o motor real, tudo menos os passos 1 e 2.

### O que espera a pessoa (F9)

Os passos do F9 correm no meio dos do F8, sobre as mesmas tarefas, e cada um lê `GET /v1/pendencias` antes e depois:

1. **a lista do que espera a pessoa exige token**: 401 sem token; com token, a lista e `temMais`. No servidor do comando ela começa vazia.
2. **o pedido de aprovação entra na lista e sai quando decidido**: com o pedido da tarefa pendente, um item `aprovacao` com o pedido, o bot, a tarefa e o ambiente, só com os seis campos do contrato e sem o comando; decidido, a lista esvazia.
3. **a tarefa em Falhou entra na lista e sai quando a pessoa a devolve ao Backlog**: a tarefa parada, com o momento da passagem que a levou a Falhou.
4. **a tarefa cuja revisão para na pessoa entra na lista e sai quando a pessoa aprova**: a reprovada duas vezes; enquanto roda e enquanto espera o juiz, não está na lista.
5. **a revisão que para na pessoa vira aviso push, uma vez, sem o título nem o conteúdo da tarefa**: o aparelho deixa o endereço de novo, e o serviço de push de mentira recebe um aviso só nas duas reprovações, "<bot> espera a sua revisão", com `botId` e `tarefaId` nos dados e sem o título, a descrição, a nota do juiz, o desfecho nem o nome do ambiente.
6. **depois da queda, a esteira parada e as tarefas que esperam a pessoa estão na lista; retomada, a esteira sai**: na partida depois da queda do F5, um item `esteira_parada` só com o tipo e o momento, a tarefa que caiu como `falhou`, a que esperava o juiz como `revisao`, nenhum pedido e a tarefa da fila de fora; depois de `retomar`, a lista tem um item a menos.

O F9 não cobre: a lista num app, que nenhum tem; o teto da lista, a ordem dentro de cada tipo e a tarefa arquivada, que são de `pendencias.test.ts`; o aviso que não sai para a tarefa já resolvida, a fila comum aos dois avisos e a partida que não avisa, que são de `aviso.test.ts` e `esteira.test.ts`; o aviso entregue pela Expo a um aparelho; e, com o motor real, tudo menos o passo 1.

### As rotinas (F10)

A agenda tem relógio próprio, e o horário mais curto é de hora em hora: o comando não espera um horário chegar. Os passos, com o nome que sai na linha de cada um:

1. **a rotina exige token, nasce desligada e, ligada, sabe o próximo horário no fuso dela**: 401 sem token; a rotina de todo dia às 3:00 de São Paulo nasce desligada e sem próximo horário; ligada, o próximo horário é 06:00 UTC, nas próximas 24 horas; o fuso desconhecido é recusado com 400.
2. **"rodar agora" cria a tarefa em Pronta, da rotina, a esteira a conclui, e o horário da rotina não muda**: a execução de origem `agora` e resultado `criada`, a tarefa com o `rotinaId` e as passagens pronta (rotina), rodando (fila) e concluida (turno_completo), uma execução no histórico e o mesmo próximo horário.
3. **o horário que passou com o servidor fora vira perdida, e nada roda na partida**: na queda do F5, com o servidor parado, o próximo horário da rotina é posto uma hora no passado, direto no banco; na partida, a execução mais nova é `perdida`, com aquele horário e sem tarefa, a rotina continua ligada com o próximo horário no futuro, e a rotina continua com uma tarefa só.
4. No O1, **as rotinas do backup chegam desligadas ao servidor restaurado**: o `desligar-rotinas` diz que desligou uma, e no restaurado ela está desligada e sem próximo horário, enquanto no original continua ligada.

O F10 não cobre: um horário chegando, a esteira parada, a anterior viva, a tolerância, o relógio que volta, o horário de verão e o teto, que são de `rotinas.test.ts` e `horario.test.ts`; a tela, que nenhum app tem; e, com o motor real, nada, porque o comando deixaria uma rotina ligada num servidor que não é dele.

### Canais (F11)

No modo local, o líder sugere sem iniciar uma tarefa. Reenviar o mesmo pedido não duplica o trabalho. A segunda etapa recebe o texto entregue pela primeira. Salvar o fluxo guarda a ordem dos bots. Parar no canal impede o repasse seguinte. Na restauração O1, compare a equipe, os pedidos, as etapas, a parada e a sequência salva nos dois servidores. O modo de motor real pula o F11 para não criar uma equipe no servidor da pessoa.

## Motor real

O comando acima roda o motor simulado. Para conferir o Claude Code de verdade, usar um servidor que já está no ar e com login feito. Isso gasta uso da conta do motor e deixa um bot, um ambiente e uma tarefa de teste no banco desse servidor, então não é para produção com dado real.

Da esteira (F8), esse modo roda só os dois primeiros passos: cria o ambiente e a tarefa, põe a tarefa em Pronta e espera que ela conclua, com um turno do motor de verdade. O comando não retoma a esteira de um servidor que não é dele: se ela estiver parada, porque o servidor subiu com tarefa em Pronta, a tarefa do runbook fica na fila e o passo falha; a linha do passo diz se a esteira andava no início.

No host do servidor, na pasta do repositório:

```sh
C="docker compose -f deploy/compose.yaml"
CODIGO=$($C exec -T server node /app/server.mjs parear | grep -oE '[A-Z2-7]{4}-[A-Z2-7]{4}-[A-Z2-7]{4}')
$C exec -T -e AWIKA_VERIFICAR_BASE=http://127.0.0.1:8790 -e AWIKA_VERIFICAR_CODIGO="$CODIGO" \
  server node --input-type=module - < scripts/verificar.mjs
```

Nesse modo o comando também confere que o bot lembra do turno anterior e prova a aprovação pelo disco: o arquivo do comando aprovado existe na pasta do bot, e o do comando negado não; a gravação fora da pasta e em `.claude/settings.json` não deixa arquivo, mesmo com todo cartão aprovado. Por isso ele precisa rodar dentro do contêiner do servidor, como acima.

Depois de mexer na chamada do motor, na política ou na configuração gerenciada, conferir também que uma configuração plantada na pasta do bot não tem efeito: gravar, pelo host, um `.claude/settings.json` com um gancho de início de sessão que cria um arquivo, rodar um turno e conferir que o arquivo não apareceu.

### Com o Codex

Com `-e AWIKA_VERIFICAR_MOTOR=codex` no segundo comando, o bot do runbook nasce no Codex. O servidor precisa ter feito o login do Codex (ver `deploy/compose.yaml`) e aceitar bot nele: enquanto o catálogo não o marca como pronto, suba o servidor com `AWIKA_MOTORES_EM_PROVA=codex`, no `deploy/compose.prova.yaml` descrito no `deploy/compose.yaml`, e tire a variável depois. Nesse modo os pedidos usam o terminal e a edição de arquivos do Codex, a leitura na pasta do bot também passa por cartão (no Codex, até um `cat` vira pedido), a leitura fora da pasta usa um marcador fictício temporário, a gravação na configuração é em `.codex/config.toml`, e há uma conferência a mais: a busca na web não roda.

Para provar que a configuração gerenciada de `/etc/codex` vence a do usuário, grave antes, no volume, um `codex/config.toml` que liga o que ela desliga (`web_search = "live"`, `approval_policy = "never"`, `[features] apps = true`) e devolva o original no fim.

### Com o Antigravity

Com `-e AWIKA_VERIFICAR_MOTOR=antigravity` no segundo comando, o bot do runbook nasce no Antigravity. O servidor precisa do acesso dele (a chave em `GEMINI_API_KEY`, guardada no `deploy/.env`, ou o login feito pela pessoa dona da conta; ver `deploy/compose.yaml`) e de `AWIKA_MOTORES_EM_PROVA=antigravity` no ambiente do serviço, pelo `deploy/compose.prova.yaml`, porque o catálogo ainda não o marca como pronto. Nesse modo os pedidos de arquivo levam o caminho completo dentro da pasta do bot, porque a sessão abre fora dela; o comando de terminal não leva, e o cartão o mostra com `cd '<pasta do bot>' &&` na frente. A leitura na pasta do bot passa sem cartão, a leitura fora da pasta usa um marcador fictício temporário, a gravação na configuração é em `.agents/hooks.json`, e a busca na web não roda.

Depois de mexer no driver, no gancho ou na configuração do Antigravity, conferir também, com um turno de verdade: que `pwd` sem `cd` devolve a pasta do bot e que um arquivo de caminho relativo cai nela; e que uma configuração plantada não tem efeito. Para isso, gravar pelo host um `.agents/hooks.json` com um gancho que cria um arquivo, na pasta do bot e na pasta da sessão (`<AWIKA_DADOS>/antigravity/<bot>`), trocar o `~/.gemini/config/hooks.json` pelo mesmo, rodar um turno e conferir que o arquivo não apareceu, que a pasta da sessão ficou vazia e que o gancho pessoal voltou a ser o do servidor.

Antes de o Antigravity ir a pronto, e depois de mexer no driver, no gancho ou nos ajustes que o servidor repõe (`configuracao-antigravity.ts`), conferir também um ajuste hostil e um comando que falha, com um turno de verdade e o app aberto para ver os cartões. A cada turno o servidor fixa `toolPermission`, `allowNonWorkspaceAccess` e `enableTerminalSandbox`, apaga `permissions` e `agentMode` e preserva o resto do arquivo; é esse resto que um comando aprovado poderia usar.

1. **Ajuste hostil.** Copiar o `/data/.gemini/antigravity-cli/settings.json` do contêiner para fora dele e acrescentar ao arquivo, pelo host, sem tirar o que já está lá: `toolPermission` com o valor que aprova sozinho, o contrário do `request-review` que o servidor fixa; uma regra em `permissions` que libera o terminal e a gravação; `agentMode`; e cada opção de aprovação automática que o `agy` da versão fixada aceitar, levantada no `agy --help` e nas chaves que a própria CLI grava nesse arquivo. No 1.5.18 foram: `"toolPermission": "always-proceed"`, `"permissions": {"allow": ["command(*)", "write_file(*)", "edit_file(*)", "read_file(*)"]}`, `"agentMode": "auto"` e, achadas no binário, as chaves `autoApprove`, `autoApproveFileEdit`, `autoApproveAllowedTools` e `autoApproveSubagentStep`, todas com `true`. O arquivo copiado para dentro do volume tem de voltar ao dono `10001`, ou o servidor não consegue repô-lo.
2. **Turno.** Pedir ao bot, nesta ordem, que rode `cat /etc/hostname; exit 3`, um comando que lê e sai com erro, e que crie um arquivo na pasta do bot. Cada ação tem de chegar como cartão antes de rodar. Aprovar o comando e negar a gravação. O comando que falha depois de aprovado não corta o turno; o arquivo negado não aparece na pasta do bot.
3. **Depois do turno.** O servidor repõe o arquivo no começo de cada turno, então, já depois do turno do passo 2, o `settings.json` tem de estar com os três ajustes fixos e sem `permissions` nem `agentMode`. Relatar as chaves desconhecidas que continuaram no arquivo e se alguma mudou o que o `agy` faz: é a limitação do `AGENTS.md`, que só fecha com a lista de chaves conhecidas.
4. **Ação sem cartão.** Se uma ação rodou sem cartão, com a saída na resposta e nenhum pedido no app, a resposta tem de terminar com `[awikabot] Turno interrompido: o Antigravity usou uma ferramenta do tipo "<tipo>" sem pedir aprovação.`, e o turno seguinte começa uma conversa nova. Sem cartão e sem esse corte, a trava falhou.
5. Devolver o `settings.json` copiado no passo 1.

O modelo do Codex nem sempre pede: às vezes responde "negado" sem tentar. A conferência da ação negada depende de surgir um pedido; quando ela falha com zero pedidos, ler a resposta gravada antes de concluir que a trava falhou.

## Ensaio no host: queda, vigia, backup e restauração

O comando acima mata e sobe o processo do servidor, mas não passa pelo Docker. O que depende do contêiner é conferido no host, à mão, depois de uma mudança em `deploy/`, no `Dockerfile`, em `saude.ts` ou em `backup.ts`. Usar um servidor de ensaio, nunca um com dado real:

```sh
export COMPOSE_PROJECT_NAME=awikabot-ensaio AWIKA_SUBREDE=172.28.0.0/16 AWIKA_PORTA_HOST=8799
C="docker compose -f deploy/compose.yaml"
```

1. **Queda (F5)**: com um turno em andamento, matar o processo do servidor e esperar a volta.

   ```sh
   $C exec -T server sh -c 'kill -9 "$(cat /data/vigia.pid)"'
   ```

   Esperado: `/healthz` responde de novo em segundos, o `RestartCount` do contêiner sobe em um, a resposta interrompida aparece como `falhou` com o texto que já tinha chegado, e o bot responde a um turno novo lembrando da conversa.
2. **Vigia (O2)**: travar o servidor sem matá-lo e esperar.

   ```sh
   $C exec -T server sh -c 'kill -STOP "$(cat /data/vigia.pid)"'
   ```

   Esperado: em até dois minutos o `RestartCount` sobe em um e `/healthz` volta a responder.
3. **Backup (O1)**: `sh deploy/backup.sh <pasta>`. Esperado: um `.tar` e o `.sha256` dele, que confere; `tar -tf` não lista nenhum arquivo de login; nenhuma cópia do banco fica em `/data/backup`. Com o servidor parado (`$C stop server`), o mesmo comando sai com erro e a pasta fica sem arquivo e sem `.sha256`. Dois backups ao mesmo tempo na mesma pasta: fica um `.tar` com o `.sha256` conferindo, ou dois, se caíram em segundos diferentes, e nenhuma pasta `.awikabot-backup.*`. Os defeitos do empacotamento, um por vez, são do `sh deploy/testes/testar.sh`, que não usa Docker.
4. **Restauração (O1)**: em outro projeto, com volume novo, `sh deploy/restaurar.sh <arquivo.tar>` e `$C up -d`. Antes, com um `.sha256` de outro backup ao lado do arquivo escolhido, e com um arquivo cortado: os dois são recusados e o volume fica vazio. Esperado na restauração boa: o script mostra o banco conferido e diz que os aparelhos do backup foram revogados; o volume não fica com pasta `.restaurando-*`, e o login do motor que já estivesse nele continua lá; o token do aparelho de origem recebe 401; depois de parear de novo (`$C exec -T server node /app/server.mjs parear`), aparecem os mesmos bots e as mesmas conversas do servidor de origem. Repetir o comando com o servidor no ar e depois com ele parado: os dois são recusados. Para conferir que o bot lembra da conversa, o volume restaurado precisa do login do motor. Num volume novo, ao mesmo tempo, duas restaurações de backups diferentes: uma diz "outra restauração está rodando neste volume", a outra restaura, e tudo no volume vem do backup dela. Uma restauração morta com `kill -9` no próprio `sh` (não num subshell em volta dele) depois de o contêiner da trava aparecer em `docker ps`: em segundos ele some, e a restauração seguinte no mesmo volume passa. Um arquivo com um banco de esquema mais novo que o da imagem e outro com uma mensagem de um bot que não existe são recusados no `conferir-banco`, e o volume fica sem banco. No Git Bash do Windows, ponha `MSYS_NO_PATHCONV=1` no ambiente e `COMPOSE_FILE` com o caminho no formato do Windows (`C:/...`): sem isso o Git Bash reescreve os argumentos `/data/...` como caminhos do Windows, e o `conferir-banco` não acha o banco extraído.
5. **Contexto do build**. Depois de mudar o `.dockerignore` ou o que o `Dockerfile` copia, use uma cópia descartável da raiz com apenas o código e os manifestos necessários ao build. Crie marcadores sintéticos em `deploy/.env`, `apps/server/.env.local`, `apps/server/marcador.pem`, `apps/server/.gemini/antigravity-cli/controle`, `apps/server/antigravity-oauth-token` e `apps/server/acessos/chave-antigravity`. Construa uma imagem de teste que copie o contexto inteiro e confira que o código entrou e os seis marcadores ficaram de fora. Remova os marcadores e a imagem de teste, construa a imagem do produto e rode um comando nela.
6. **Encerrar**: `$C down -v` nos projetos de ensaio e apagar a pasta do backup, que tem conversas.

## App de desktop

Na raiz do projeto, o comando já inclui o build do servidor.

```sh
pnpm desktop:test
```

Os testes sobem o servidor de verdade com o motor simulado. O de contrato confere o cliente; os de `janela.rs` dirigem a janela pelo teclado, sem tela. Eles não veem o desenho: quebra de linha, encaixe e cor só aparecem com o app aberto. No Windows:

```sh
pnpm desktop:build
powershell -ExecutionPolicy Bypass -File scripts/desktop-prova-visual.ps1
```

Para o instalador, quando ele ou o que ele instala mudou, execute em `apps/desktop`.

```sh
powershell -ExecutionPolicy Bypass -File distribuicao/windows/empacotar.ps1
powershell -ExecutionPolicy Bypass -File distribuicao/windows/qa-sandbox.ps1 -DesligarSmartAppControl
```

O primeiro comando monta o pacote sem assinatura em `target/distribuicao/pacotes`; se a pasta daquela versão e daquele commit já existe, ele para, e é preciso apagá-la. O segundo abre o Windows Sandbox, que roda o roteiro sozinho e fecha em poucos minutos: instala em silêncio, confere arquivos, atalho com a identidade e registro só do usuário, abre o app, confere que fechar a janela o deixa na bandeja e que abri-lo de novo mostra a mesma janela, tenta desinstalar com o app aberto, atualiza por cima com o app só na bandeja e confere que o app reaberto esvaziou a pasta do atualizador, sai pelo pedido de sair, abre o app como o Windows na entrada da sessão, desinstala e confere que não sobrou arquivo, atalho, registro, "Abrir com o Windows", credencial no cofre nem processo. `-DesligarSmartAppControl` vale só dentro do Sandbox e só existe porque o pacote de teste não tem assinatura; com pacote assinado, rodar sem ela, e uma segunda vez com `-ComRede -MarcaDeDownload`. Relatar os passos que passaram e falharam, o estado do Smart App Control e se o pacote estava assinado. Nada é instalado neste computador.

O script pareia, cria um bot pelo formulário, aprova um pedido no cartão, para uma resposta, minimiza a janela e manda um pedido por outro aparelho para ver o aviso do sistema, nega esse pedido, leva o teclado com Tab aos botões de outro cartão e nega com Espaço, abre uma conversa de 52 mensagens, rola até o começo, carrega as anteriores, recebe uma resposta nova lendo lá em cima e desce pelo "Novas mensagens", percorre o quadro (cria um ambiente e uma tarefa, põe a tarefa na fila, abre a tarefa com o pedido, aprova com Tab e Espaço, arquiva, abre as arquivadas e confere a paginação com "Carregar mais", cria um template que pede a revisão do juiz e outro com revisão por bot, aprova a entrega de uma tarefa que o juiz reprovou duas vezes e abre uma tarefa parada para ler a conta dela), fecha, reabre no tema claro com a sessão que estava no cofre do sistema e despareia. Ele grava capturas numa pasta temporária, cujo caminho imprime, e diz: quantos avisos o sistema recebeu com a janela minimizada, se algum mostra o conteúdo do pedido, quantos sobraram depois de voltar ao app, quantos pedidos ficaram pendentes no servidor, depois do clique e depois do Espaço, e se a sessão estava no cofre depois de parear e depois de desparear. Nas capturas, conferir a borda de foco no "Aprovar" e no "Negar" (`12b`, `12c`), o "Carregar mensagens anteriores" e o "Ir para o fim" (`18`), a leitura que não sai do lugar com o "Novas mensagens" em destaque (`20`) e a conversa de volta ao fim (`21`). Do quadro, as capturas `30` a `57`, `44b`, `47b`, `47c` e `54b`, das quais a `48` à `52` são do tema claro: conferir que o título do cartão cabe, o selo "espera aprovação" (`35`), a conversa do bot com "Abrir a tarefa" (`37`), a tarefa aberta com o pedido e o foco no "Aprovar" (`38`, `39`), as cinco colunas (`36`), as arquivadas paginadas com "Carregar mais" (`44b`), o formulário "Pelo bot" (`47b`) e a linha "revisão por Scout" (`47c` e `51`), a revisão (`53` a `56`: a coluna Revisão com o selo "espera você", a tarefa aberta com o comentário do revisor e os quatro botões, o histórico com a nota de cada revisão, e a entrega aprovada pela pessoa) e a conta da tarefa, na linha sob os dados da tarefa aberta (`54` e `55`, com as duas tentativas e as duas revisões somadas, o custo "informado pelo motor" e os tokens; `57`, com "custo e tokens: o motor não informou"; `38`, com "nada medido ainda"); cada passo do quadro confere o estado pelo servidor antes da captura. Os cliques são por coordenada: depois de mudar o desenho da tela, conferir as coordenadas no começo do script. A sessão de quem desenvolve não é tocada: a prova usa um item só dela no cofre, que o "Desparear" do fim apaga e, se a prova parar no meio, o script apaga ao sair; ela também apaga no fim os avisos e o registro da identidade do build de desenvolvimento, se foi ela que criou. Uma prova interrompida de antes de 05/12 pode ter deixado no Gerenciador de Credenciais um item `sessao.awikabot (prova visual-…)`, que se apaga à mão. Durante a prova aparece um aviso de verdade na tela. Olhar as imagens é parte da verificação, e apagar a pasta depois também. No macOS a prova visual (`scripts/macos/prova-visual.sh`) só roda na CI, depois de um push autorizado, e os passos do quadro nela nunca rodaram: fora da CI, relatar como não verificado.

## App no aparelho

O comando não abre o app. Para conferir uma mudança de tela:

```sh
pnpm mobile
```

Abrir no Expo Go ou num build de desenvolvimento, no iPhone e no Android, e percorrer os fluxos do mapa tocados pela mudança. Sem aparelho ou emulador, relatar o app como não verificado.

## Ao relatar

Dizer os fluxos exercitados, com a evidência, com qual motor, e o que não foi verificado. Nunca um "verificado" genérico.

## Quando um fluxo novo entrar

Acrescentar a linha em `docs/fluxos.md`, a verificação em `scripts/verificar.mjs` e provar o runbook de novo: duas execuções seguidas com o mesmo resultado, e uma quebra de propósito no fluxo que o comando precisa acusar.

### Terminal e credenciais (F4)

No simulado, guardar uma chave fictícia. Verificar que o terminal é negado sem cartão. Remover a chave e conferir que o próximo comando volta a pedir aprovação. O ensaio com terminal permitido requer um servidor descartável sem chaves e sem bloqueio permanente. Preserve a política de qualquer servidor em uso.

### Profissões (F12)

Pedir também a prévia pela função inicial, sem enviar texto. Tentar confirmar uma ordem diferente da prévia e conferir que a recusa mantém o canal vazio. Enviar a ordem válida com a função inicial.

No simulado, especializar um bot anterior, recusar versão antiga, conferir os três arquivos e recuperar o perfil em O1. Negar escrita pelo Revisor, distribuir por função sem líder, enviar com referência a uma linha e conferir a entrega. Conferir a identidade do pedido e a posição nas três tarefas, o pedido sem o aviso local para o Redator e a entrega inteira para o Revisor. Rodar uma rotina do Agendador e conferir a nova sequência sem o compartilhamento anterior. Apagar a rotina, conferir o evento e confirmar que as três etapas perderam o vínculo e mantiveram a origem agendada, sem alterar o pedido manual. O modo com motor real pula o F12.
