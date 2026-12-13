# Aprovações: política, gancho e decisores

Para quem vai mexer em `apps/server/src/politica.ts`, no gancho, em `decisao.ts` e `juiz.ts`, nas rotas de aprovação ou no que os apps mostram e buscam dos pedidos. As invariantes que valem para qualquer tarefa estão no [`AGENTS.md`](../AGENTS.md); aqui fica o que é só desta área e o texto completo das regras que lá aparecem resumidas.

A trava do Codex e a do Antigravity, que não passam pelo gancho do Claude Code, estão em [`motores.md`](motores.md). O cartão do desktop está em [`desktop.md`](desktop.md), e o aviso push, em [`aviso-push.md`](aviso-push.md).

## Política de ferramentas e cartão

No [modo isolado](isolamento-motores.md), as perguntas de ferramenta atravessam a entrada e a saída padrão do executor. O gancho da CLI só conhece a porta local do próprio contêiner e um identificador gerado ali. O servidor usa o vínculo original do turno para consultar a política e envia a decisão pelo mesmo canal. O executor não recebe o token de pareamento nem acesso à rota de decisão de um cartão.

O terminal depende também do [estado dos acessos](motores.md#proteção-do-terminal). O gancho aplica a política da profissão e da ferramenta primeiro. Para comandos e ferramentas desconhecidas, verifica o bloqueio antes de abrir um cartão e de novo ao receber uma aprovação. Se o turno terminou ou uma chave apareceu nesse intervalo, a ação é negada. A decisão da pessoa registrada no histórico continua sendo a que ela tomou. Ela não comprova que o comando rodou.

O bloqueio mantém as regras próprias de leitura, edição, `TodoWrite`, `WebFetch` e `WebSearch`. Um Revisor continua sem escrita. Uma gravação permitida pela profissão continua precisando do cartão e de um caminho válido. A lista de ferramentas do perfil descreve o limite da profissão. A condição do servidor pode restringi-la a cada pedido.

- **O cartão mostra a ação inteira, ou ela não é perguntada**: a aprovação libera a ação como o motor a pediu, e o cartão leva até `LIMITES.resumoAprovacao` caracteres. O resumo nunca é cortado: comando, gravação ou pedido de ferramenta desconhecida que não cabe inteiro é negado sem cartão, com o motivo de dividir a ação (`avaliarFerramenta`, em `politica.ts`). A conta é a do contrato, em caracteres: um emoji vale um, mesmo ocupando duas unidades no texto do JavaScript (`cabeNoCartao`); o teste confere que o resumo aceito passa no esquema e que o primeiro recusado não passa. Aumentar o limite é mudar o contrato, e os apps já publicados recusam um resumo maior.
- **O caminho vale como o motor o lê**: o gancho recebe o caminho como o modelo o escreveu, e o Claude Code só o interpreta depois, tirando os espaços das pontas e trocando o `~` do começo pela pasta do usuário do motor, que na imagem é o volume. No 2.1.332 é assim que chega o `path` do Glob e do Grep; o Read e o Write chegam já expandidos. Por isso caminho e padrão que começam com `~` (também `~usuario`) são negados sem cartão, e o caminho tem de ficar na pasta lido com e sem os espaços das pontas. Mudou a versão do Claude Code, confere-se de novo o que o gancho recebe nesses campos.

## Decisores

- **Decisor decide pergunta, nunca aprovação**: `apps/server/src/decisao.ts` é a interface de decisor e a escada da decisão, e não conhece as aprovações. Toda resposta é conferida ali contra o esquema da pergunta; fora dele, ilegível, atrasada ou de um decisor que falhou, a pergunta sobe um degrau, e sem decisão vai à pessoa. Nenhuma dessas vira "sim". O juiz (`juiz.ts`) é um turno do motor numa conversa nova, sem ferramentas, com a resposta presa ao esquema (`--json-schema` no Claude Code, `outputSchema` no Codex); o token do turno dele só deixa passar a `StructuredOutput` e nunca chega a um cartão. No bot revisor do Claude Code (`permitirLeitura: true`), o turno recebe `--tools=Read,Glob,Grep` (mantendo `--strict-mcp-config --setting-sources=user`) e o gancho registra o decisor com `pastaDeLeitura` igual à pasta do ambiente (`avaliarFerramentaDoDecisor`, em `politica.ts`): além da `StructuredOutput`, só ferramentas de leitura (`SO_LEITURA`) dentro da pasta do ambiente passam; gravação, comando, rede, `TodoWrite`, ferramenta desconhecida e leitura fora da pasta são negados sem cartão. No Codex, o bot revisor continua sem ferramentas e julga só pelo texto. O contexto da pergunta vai ao motor como dado, cercado por uma marca que muda a cada pergunta.
- **A esteira usa o juiz ou o bot revisor para revisar a entrega de uma tarefa, e só para isso**: a tarefa cujo template tem `revisao: juiz` ou `revisao: bot` passa por uma pergunta de escolha entre `aprovada` e `reprovada` antes de chegar a Concluída (`revisao.ts` e `esteira.ts`; a regra inteira está em [`servidor.md`](servidor.md), em "A revisão da entrega (juiz ou bot revisor)"). A resposta do decisor decide a coluna da tarefa, nunca um pedido de aprovação: o pedido de aprovação de uma tarefa continua indo só à pessoa, pelo cartão. Sem decisão, a tarefa para em Revisão à espera da pessoa; não é dada por aprovada nem roda de novo. O que o revisor lê, a tarefa, a entrega do bot e (no bot revisor do Claude Code) os arquivos da pasta do ambiente, é dado e não instrução. O `motivo` que ele devolve é texto de um modelo: a tentativa seguinte o recebe como comentário, depois de um aviso de que não é ordem de quem pediu a tarefa, e os apps o recebem na nota da passagem.

## Histórico e lista de pedidos

No desktop, o sucesso de uma busca só altera a lista e o estado de carga se ainda pertencer à rodada atual. Uma lista vazia antiga que chega depois da reconexão pode esconder um pedido pendente mesmo sem evento intermediário. A recusa do token continua vinculada à sessão que fez o pedido.

- **O histórico leva os pedidos resolvidos; os pendentes, não**: a página de `GET /v1/bots/:id/mensagens` traz, em `aprovacoes`, os pedidos já resolvidos das mensagens dela, e é assim que a conversa mostra o desfecho a quem abre o app depois. O pendente tem lista (`GET /v1/aprovacoes`) e evento próprios e nunca entra por esse campo. O campo é opcional no contrato: um cliente novo aceita a página de um servidor que ainda não o manda. A regra de guardar (`aplicarResolvidas` no celular, `aplicar_resolvidas` no desktop) é a mesma dos dois lados. A busca dessas aprovações usa o índice `aprovacoes_por_mensagem`; `banco.test.ts` confere o plano da consulta.
- **A busca dos pendentes não falha calada, no celular e no desktop**: o pedido que já esperava antes de o app conectar só chega por `GET /v1/aprovacoes`, nunca por evento. O armazém guarda a situação dessa busca (`cargaDeAprovacoes`: `carregando`, `pronta` ou `falhou`), e a recarga da sessão (`criarRecarga`, em `apps/mobile/src/lib/recarga.ts`) tenta de novo sozinha, com espera crescente, até dar certo. Enquanto está em `falhou`, a conversa avisa e oferece "Buscar pedidos de novo". A recarga para quando a sessão acaba. O desktop segue a mesma regra, com as mesmas esperas (`crates/cliente/src/recarga.rs`): a janela guarda a situação da busca e a tentativa marcada na sessão, que as descarta quando acaba, e o botão "Buscar pedidos de novo" começa uma rodada na hora.

## Ferramentas por profissão

O servidor associa a função cadastrada ao token do turno. `politica.ts` usa a mesma lista para gerar `ferramentas.json` e para restringir os pedidos antes das regras de caminho, conteúdo e aprovação. Uma skill importada ou o título escolhido pela pessoa não ampliam as permissões. Bots sem profissão preservam a política anterior.

| Base | Ferramentas possíveis |
|---|---|
| Agendador | Nenhuma ferramenta do motor. A agenda é do servidor |
| Revisor, Analista e personalizada | Leitura na pasta de trabalho |
| Redator | Leitura e edição sujeita a aprovação |
| Pesquisador | Leitura e consulta web sujeita a aprovação |
| Programador | Leitura, edição e terminal sujeitos a aprovação |

Disponibilidade depende do motor. Um comando aprovado no terminal tem os efeitos do comando inteiro. A política restringe as ferramentas que o motor solicita, sem classificar o conteúdo de uma resposta. Para o parecer de template, só entram revisores especializados ou bots anteriores sem profissão. A política restrita do decisor permanece em vigor.
