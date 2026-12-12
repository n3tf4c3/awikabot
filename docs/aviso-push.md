# Aviso push

A preparação usa `criarRecarga` com `serializar` por sessão. Ao voltar ao app durante um registro, a última solicitação aguarda a anterior e lê de novo a permissão. Assim, a remoção no servidor ocorre depois de um registro que ainda estava a caminho. Encerrar a sessão invalida a espera e cancela novas tentativas.

Para quem vai mexer no aviso push: `apps/server/src/aviso.ts`, o endereço de aviso em `dispositivos.ts`, a chamada da esteira em `esteira.ts` e, no celular, `apps/mobile/src/lib/aviso-push.ts` e `apps/mobile/src/hooks/use-aviso-push.ts`. A regra geral, a de que nenhum aviso leva o conteúdo do pedido, está no [`AGENTS.md`](../AGENTS.md). O que ainda falta para o aviso chegar a um aparelho está em [`limitacoes.md`](limitacoes.md).

- **Aviso push só com o nome do bot**: cada pedido de aprovação vira aviso push para os aparelhos que deixaram o endereço (`PUT /v1/dispositivo/aviso`), pelo serviço de push da Expo, que o entrega à Apple e ao Google (`AvisoPush`, em `apps/server/src/aviso.ts`). O aviso passa por terceiros e aparece na tela de bloqueio: leva só "<bot> pede aprovação" e o id do bot, nunca a ferramenta, o comando ou o conteúdo; quem decide lê o pedido inteiro no cartão.

  A tarefa cuja revisão para na pessoa também vira aviso (`avisarRevisao`; `PLANO.md`, etapa 9, passo 1): "<bot> espera a sua revisão", com o nome do bot que a executou e, nos dados, o id do bot e o da tarefa. O título e a descrição da tarefa, a entrega, o que o juiz disse, o desfecho e o ambiente não saem do servidor. Quem dispara é a esteira, uma vez, no veredito que deixa a tarefa à espera da pessoa (`aoPararNaPessoa`, ligada no `main.ts`): sem decisão do juiz ou reprovada vezes demais. A aprovada, a reprovada que volta à fila, a edição da tarefa que já esperava e a tarefa que passa a esperar a pessoa numa partida do servidor não avisam. O serviço de push tenta entregar por um dia (`VALIDADE_DO_AVISO_DA_REVISAO_MS`), e não pelos quinze minutos de um pedido: a tarefa espera sem prazo. O canal do Android é o mesmo dos pedidos, `aprovacoes`, o único que o app cria.

  O aviso é melhor esforço: falha do serviço não muda nada no pedido nem na tarefa, e o endereço que o serviço diz não existir mais é esquecido.

  Os envios passam por uma fila só (`AvisoPush`), comum aos dois avisos: no máximo dois saindo ao mesmo tempo e cinquenta esperando; o aviso do pedido que venceu na espera não sai, nem o da tarefa que deixou de esperar a pessoa, conferida no banco na hora de sair (`tarefaEsperaAPessoaNaRevisao`); e cada lote de cem confere de novo os aparelhos ativos antes de ir ao serviço.

  Revogar o aparelho apaga o endereço dele, e o mesmo endereço não fica em dois aparelhos. A gravação do endereço confere, dentro da transação e antes de tirá-lo de outro aparelho, se o aparelho ainda vale: a de um pareamento revogado enquanto o corpo do pedido chegava é recusada com 401 e não tira o endereço do pareamento novo do mesmo celular (`gravarEnderecoDeAviso`, em `dispositivos.ts`).

  `AWIKA_AVISO_PUSH` diz para onde vai: `expo` (padrão), `desligado`, ou o endereço de um serviço de mentira, como o do `pnpm verificar`.

  No app, o registro (`prepararAviso`, em `apps/mobile/src/lib/aviso-push.ts`) só acontece com projeto na conta Expo, num aparelho e com a permissão dada, e roda na abertura do app com sessão e em cada volta a ele (`use-aviso-push.ts`).

  Sem a permissão, o app pede ao servidor que esqueça o endereço que tenha deixado antes, e, se o servidor não confirma, tenta de novo com espera crescente; só a sessão que começou a preparação fala com o servidor; o toque no aviso abre a conversa do bot, e o toque no aviso de uma revisão, que traz o id da tarefa, abre a lista "Precisa de você", porque o celular não tem tela de tarefa (`tarefaDoAviso`); só um id no formato do contrato, de um bot que a sessão atual conhece, vale (`destinoDoAviso`); o de outro servidor, pareado antes, mostra que a conversa está indisponível.

  O "Desparear" do celular, depois de a sessão sair, desliga o aviso no próprio aparelho (`desligarAvisoNoAparelho`, com o `unregisterForNotificationsAsync` do `expo-notifications`): se o servidor não respondeu à revogação, o endereço que ficou lá deixa de valer no serviço de push, e o servidor o esquece no aviso seguinte. Antes de a sessão sair, a preparação do aviso ainda em curso poderia registrar o aparelho de novo; por isso a obtenção do endereço também fica presa à sessão.
