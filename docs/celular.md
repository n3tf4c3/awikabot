# Celular: regras da área

Para quem vai mexer em `apps/mobile`. As invariantes que valem para qualquer tarefa estão no [`AGENTS.md`](../AGENTS.md); aqui fica o que é só desta área e o texto completo das regras que lá aparecem resumidas.

Regras vizinhas: o aviso push está em [`aviso-push.md`](aviso-push.md); a busca dos pedidos pendentes, que o celular e o desktop seguem do mesmo jeito, em [`aprovacoes.md`](aprovacoes.md); o ícone, que tem um gerador para o celular, em [`desktop.md`](desktop.md). O que foi visto num aparelho, e o que não foi, está em [`limitacoes.md`](limitacoes.md).

## Sessão e servidor

- **401 só derruba a sessão que fez o pedido**: o app captura a sessão no início do pedido e só a apaga se ela ainda for a atual, e só quando o corpo do 401 traz o código `nao_autenticado` do servidor. Um 401 de proxy ou túnel e um erro de rede nunca deslogam.
- **Cliente do app testado contra o servidor**: `apps/server/src/contrato-app.test.ts` usa a lógica de `apps/mobile/src/lib` pela rede. Rota ou evento novo que o app consome ganha um caso ali.
- **Endereço do servidor no app**: `https://` sempre, menos `localhost` e endereços de rede privada, que aceitam `http://`. A regra existe em dois lugares, no celular (`endereco-servidor.ts`) e no desktop (`endereco.rs`), e os dois testam contra a mesma tabela, `packages/core/casos/endereco-servidor.json`. Mudar a regra é mudar a tabela e os dois lados.

## Campos e formulários

- O contador do nome recebe o valor bruto e apara as pontas apenas na contagem. As instruções preservam espaços. Durante a edição, a referência do bot no estado identifica se chegou uma versão nova enquanto o PATCH corria. Nesse caso, a operação conserva o bot atual e busca de novo a lista. O turno e a tarefa ativa ficam juntos. Na tela de edição, a própria lista permite tentar outra vez ou voltar se a busca falhar.

- **No celular, o contador conta como o contrato**: o campo com limite (`Campo`, com `limite`) mostra os caracteres pela conta do esquema (`contarCaracteres`, em `apps/mobile/src/lib/texto.ts`), não pelo `length` do JavaScript. O campo nativo conta unidades, então recebe um teto folgado (`tetoDoCampoNativo`), que nunca barra um texto que o contrato aceita; quem diz que passou do limite é o erro do formulário. O teste usa a mesma tabela do formulário, `packages/core/casos/bot-entrada.json`. Os formulários de bot e de pareamento só avisam depois de uma tentativa de enviar, e dali em diante o aviso de cada campo acompanha o que está nele: sai quando o campo volta a valer e volta se ele errar de novo (`avisosQueSeguem`, em `apps/mobile/src/lib/avisos.ts`, usada por `errosAposMudanca` e `errosDoPareamentoAposMudanca`). O campo de mensagem da conversa tem o mesmo teto, sem contador: a mensagem que passa do limite não sai, e a tela diz qual é o limite (`mensagem_longa_demais`, em `operacoes.ts`).

## Precisa de você

- **A lista vem da rota e se mantém pelos eventos**: o celular não tem quadro nem guarda tarefas, então busca `GET /v1/pendencias` ao abrir a sessão, a cada `ressincronizar` e quando a fila para, e tenta de novo sozinho se a busca falha (`recargaDePendencias`, em `provedores/dados.tsx`). Entre as buscas, `tarefa_salva`, `ambiente_apagado` e `esteira_mudou` mantêm a lista (`apps/mobile/src/lib/pendencias.ts`). A regra de quando uma tarefa espera a pessoa é a do contrato, `pendenciaDaTarefa`, testada pela tabela `packages/core/casos/pendencia-da-tarefa.json`.
- **Os pedidos vêm do estado das aprovações**, não da lista do servidor: o pedido que chega com o app aberto entra na hora, pelo mesmo evento que põe o cartão na conversa.
- **Resposta velha não desfaz evento**: quem busca a lista guarda a revisão das pendências antes do pedido, e a tarefa, o ambiente ou a fila que um evento mudou durante ele ficam como o evento os deixou (`aplicarListaDePendencias`).
- **A lista não decide nada e não leva conteúdo**: o toque num pedido abre a conversa do bot, onde está o cartão. A tarefa e a fila aparecem sem título e sem ação, com o nome do bot. Nenhuma linha leva o resumo do pedido.
- **Servidor anterior à rota**: o 404 com `nao_encontrado` vira `sem_rota`, a busca não se repete e a tela diz que só os pedidos aparecem. Puxar para atualizar usa as duas recargas da sessão. A falha agenda nova busca. A lista cortada pelo servidor (`temMais`) recebe aviso próprio. A tela só declara a lista vazia após sucesso das duas buscas sem corte.
- **O aviso da Revisão abre a lista**: o toque no aviso que traz o id de uma tarefa leva a "Precisa de você" (`tarefaDoAviso`, em `lib/aviso-push.ts`); o aviso de pedido continua abrindo a conversa.

## Integrações Google

- **Tela dedicada e helpers puros**: a tela **Integrações Google** (`src/app/google.tsx`, aberta pelo alto da lista de bots, com contador ao vivo de aprovações externas pendentes) usa as rotas autenticadas em `src/lib/api.ts`, os eventos SSE em `src/lib/dados.ts` (`google_aprovacao_pedida`/`google_aprovacao_resolvida`) e a lógica pura em `src/lib/google.ts` (com testes em `src/lib/google.test.ts`, `src/lib/dados.test.ts` e contrato em `apps/server/src/contrato-app.test.ts`). Mostra o estado da conta e dos seis serviços, a prévia exata dos escopos antes do consentimento OAuth (com campo mascarado e sem rascunho para o código), permissões leitura/escrita por bot (sinalizadas na linha do bot), cartões de aprovação externa ao vivo e desconexão imediata com confirmação. Em servidor anterior (`404` `nao_encontrado`), exibe aviso sem quebrar a sessão.
