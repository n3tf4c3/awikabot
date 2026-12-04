# Aviso push

Para quem vai mexer no aviso push: `apps/server/src/aviso.ts`, o endereço de aviso em `dispositivos.ts`, e, no celular, `apps/mobile/src/lib/aviso-push.ts` e `apps/mobile/src/hooks/use-aviso-push.ts`. A regra geral, a de que nenhum aviso leva o conteúdo do pedido, está no [`AGENTS.md`](../AGENTS.md). O que ainda falta para o aviso chegar a um aparelho está em [`limitacoes.md`](limitacoes.md).

- **Aviso push só com o nome do bot**: cada pedido de aprovação vira aviso push para os aparelhos que deixaram o endereço (`PUT /v1/dispositivo/aviso`), pelo serviço de push da Expo, que o entrega à Apple e ao Google (`AvisoPush`, em `apps/server/src/aviso.ts`). O aviso passa por terceiros e aparece na tela de bloqueio: leva só "<bot> pede aprovação" e o id do bot, nunca a ferramenta, o comando ou o conteúdo; quem decide lê o pedido inteiro no cartão.

  O aviso é melhor esforço: falha do serviço não muda nada no pedido, e o endereço que o serviço diz não existir mais é esquecido.

  Os envios passam por uma fila só (`AvisoPush`): no máximo dois pedidos avisados ao mesmo tempo e cinquenta esperando, o aviso do pedido que venceu na espera não sai, e cada lote de cem confere de novo os aparelhos ativos antes de ir ao serviço.

  Revogar o aparelho apaga o endereço dele, e o mesmo endereço não fica em dois aparelhos. A gravação do endereço confere, dentro da transação e antes de tirá-lo de outro aparelho, se o aparelho ainda vale: a de um pareamento revogado enquanto o corpo do pedido chegava é recusada com 401 e não tira o endereço do pareamento novo do mesmo celular (`gravarEnderecoDeAviso`, em `dispositivos.ts`).

  `AWIKA_AVISO_PUSH` diz para onde vai: `expo` (padrão), `desligado`, ou o endereço de um serviço de mentira, como o do `pnpm verificar`.

  No app, o registro (`prepararAviso`, em `apps/mobile/src/lib/aviso-push.ts`) só acontece com projeto na conta Expo, num aparelho e com a permissão dada, e roda na abertura do app com sessão e em cada volta a ele (`use-aviso-push.ts`).

  Sem a permissão, o app pede ao servidor que esqueça o endereço que tenha deixado antes, e, se o servidor não confirma, tenta de novo com espera crescente; só a sessão que começou a preparação fala com o servidor; o toque no aviso abre a conversa do bot, e só um id no formato do contrato, de um bot que a sessão atual conhece, vale (`destinoDoAviso`); o de outro servidor, pareado antes, mostra que a conversa está indisponível.

  O "Desparear" do celular, depois de a sessão sair, desliga o aviso no próprio aparelho (`desligarAvisoNoAparelho`, com o `unregisterForNotificationsAsync` do `expo-notifications`): se o servidor não respondeu à revogação, o endereço que ficou lá deixa de valer no serviço de push, e o servidor o esquece no aviso seguinte. Antes de a sessão sair, a preparação do aviso ainda em curso poderia registrar o aparelho de novo; por isso a obtenção do endereço também fica presa à sessão.
