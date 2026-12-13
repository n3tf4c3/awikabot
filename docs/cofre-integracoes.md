# Cofre de integrações

## Primeira entrega no desktop

No código de desenvolvimento de 12/12/2026, o desktop consulta a última compilação de um projeto Expo/EAS. O conector roda no computador da pessoa. Use um servidor de bots isolado, sem acesso à sessão, aos arquivos ou ao cofre do usuário do desktop. Um programa com os mesmos direitos locais da pessoa pode ter acesso às credenciais. A separação depende dessa fronteira.

1. Na conversa do bot, abra **Cofre**. Para pedir a consulta, uma skill pode instruir o bot a responder apenas com `[expo:status]`. Isso destaca **Consultar Expo** no cabeçalho. Nenhum texto do bot dispara uma operação.
2. Informe o UUID do projeto (`extra.eas.projectId`) e um [token de acesso limitado do Expo](https://docs.expo.dev/accounts/programmatic-access/). Selecione **Guardar neste computador**. A gravação local não testa a conta nem libera acesso. O primeiro pedido ao Expo sai ao consultar. Não cole tokens na conversa. O formulário não limpa o histórico da área de transferência do sistema.
3. Escolha **Consultar uma vez** ou **Consultar e permitir até revogar**. A opção recorrente reserva a conexão ao bot indicado pelo ID. Para uma nova consulta, abra o cartão e clique em **Consultar novamente**. A opção de uso único consome uma tentativa inclusive em caso de falha. Fechar ou pressionar Esc dispensa o pedido. O cartão expira em dois minutos, limpa os campos e retém o foco fora da conversa.
4. Confira o estado. **Enviar estado ao bot** inicia um turno e pode consumir uso da conta do motor. A mensagem é uma frase fixa, sem o UUID, o token ou a resposta bruta. O rascunho da conversa é preservado. Fechar descarta o resultado.
5. **Revogar e remover conexão local** cancela o uso local e apaga a conexão, inclusive a autorização recorrente. Para substituir o token, conecte novamente. Revogue também no [painel do Expo](https://expo.dev/settings/access-tokens) para invalidá-lo no provedor. Uma consulta já enviada pode terminar no provedor.

O painel mostra o total de tentativas autorizadas e as últimas cinco atividades locais da sessão. Há uma conexão por pareamento neste computador. O item nativo contém a sessão e um campo privado opcional do conector. A sessão serializada pelo cliente não contém esse campo. A limpeza no despareamento, na recusa autenticada do aparelho e na desinstalação usa o mesmo mecanismo da sessão. Os logins dos motores não mudam.

O cliente usa uma [consulta de builds do EAS](https://github.com/expo/eas-cli/blob/main/packages/eas-cli/src/graphql/queries/BuildQuery.ts) reduzida a ID e estado, com [autenticação do cliente GraphQL do Expo](https://github.com/expo/eas-cli/blob/main/packages/eas-cli/src/commandUtils/context/contextUtils/createGraphqlClient.ts). O código fixa o endereço HTTPS e recusa redirecionamentos, erros parciais, respostas acima de 16 KiB, projetos divergentes e estados desconhecidos. O Expo também pode devolver uma recusa de acesso com HTTP 200. Se o projeto estiver ausente e todos os erros trouxerem `extensions.errorCode` igual a `UNAUTHORIZED_ERROR`, o cartão orienta a conferir o token e as permissões. Erros mistos, dados parciais e mensagens em texto livre não identificam uma recusa. Uma lista vazia só indica que não há builds quando o ID corresponde ao projeto e a resposta não tem erros.

O desenho a seguir orienta a expansão para múltiplas integrações e rotinas. A primeira entrega não implementa um serviço de cofre remoto, OAuth do Google, publicação, senhas genéricas ou uso autônomo.

## Primeiro uso previsto para outros conectores

A pessoa pede ao bot de Engenharia Mobile que confira a última compilação do projeto escolhido. O bot solicita a operação pelo nome. Um cartão do aplicativo mostra quem pediu, qual conta e projeto serão usados, o que o bot poderá fazer e qual informação receberá. O texto do bot não pode desenhar o cartão nem escolher o endereço de autenticação.

1. A pessoa escolhe uma conexão existente ou conecta o serviço. Para o [Expo](https://docs.expo.dev/accounts/programmatic-access/), preferir um token limitado à conta e à função necessárias. Para o [Google](https://developers.google.com/identity/protocols/oauth2/resources/best-practices), pedir autorização OAuth por serviço conforme a necessidade.
2. Quando precisar digitar um segredo, a pessoa usa um formulário nativo separado da conversa, mascarado e sem rascunho, cópia, telemetria ou recuperação do valor. O aplicativo exige transporte autenticado e cifrado mesmo em rede local. Ao cancelar, expirar ou enviar, descarta o campo. Se o serviço exigir senha, só aceitar quando houver um conector específico capaz de usá-la sem expô-la ao bot.
3. Conectar e conceder acesso são decisões separadas. Por padrão, o cartão oferece uma consulta para o bot indicado. Uma autorização recorrente exige escolha explícita e fica visível no cofre. Mostrar no perfil do bot o ícone do serviço e as ações habilitadas.
4. O bot recebe uma resposta fechada, como “compilação concluída”. Não recebe cabeçalhos, links assinados, saída de terminal, texto livre do provedor ou dados de autenticação. Ações como publicar, enviar ou apagar exigem outra autorização, específica para o conteúdo e o destino. Publicação fica fora da primeira entrega.

## Limite de confiança

O [item 69 da auditoria](auditoria-achados.md) e as [limitações do terminal](limitacoes.md) impedem tratar a pasta de acessos dos motores como esse cofre. Um comando aprovado no contêiner atual tem os direitos do processo sobre o volume. Cifrar o arquivo e disponibilizar a chave ao mesmo processo também mantém esse problema.

- **Plano de controle.** Separar a identidade que autoriza da identidade que executa turnos. O bot e seus subprocessos não podem alcançar o cofre, os dados de pareamento, a autoridade de concessão ou seu material de assinatura. O conector deve verificar a autorização por um canal autenticado independente do texto produzido pelo modelo. Separar apenas o processo, mantendo os mesmos volumes e direitos, é insuficiente.
- **Cofre e conector.** Usar um cofre existente ou serviço isolado com armazenamento cifrado e chave administrada separadamente. Só o conector pode obter o segredo para a chamada ao provedor. A interface de uso oferece operações tipadas. Não oferece leitura de credenciais, HTTP genérico, execução de scripts ou injeção em variáveis do motor. A pessoa pode substituir ou desconectar uma credencial sem recuperá-la em texto.
- **Autorização.** Vincular a concessão ao titular, serviço, versão da conexão, bot, ambiente, projeto, operação e parâmetros aprovados. Identificar o bot pelo turno autenticado. Verificar a função e os direitos do provedor. Negar por padrão. Líder, revisor, tarefa seguinte e fluxo salvo não herdam acesso. Uma rotina precisa de concessão recorrente válida no disparo e no uso.
- **Uma vez.** Vincular ao pedido, tentativa e prazo. Reservar o uso atomicamente antes da chamada. Não reutilizar a concessão após falha ou resposta ambígua. Revalidar permissões imediatamente antes de enviar. Expirada a autorização, só a pessoa pode renová-la.
- **Rede e resposta.** Fixar serviço, método, operação e destinos no conector. Não seguir redirecionamentos arbitrários. A conta e o projeto vêm de recursos autorizados. Traduzir respostas e erros para um conjunto fechado de estados. Não executar código do projeto no processo com a credencial.
- **Revogação.** Cancelar concessões e pedidos em espera, inclusive os de rotinas e os anteriores a uma troca da credencial. Desconectar localmente mesmo se o provedor estiver fora. Informar quando a revogação no provedor exigir ação adicional. A revogação não desfaz uma ação já aceita pelo provedor.
- **Registros.** Manter somente metadados necessários para explicar quem autorizou, qual bot usou, em qual projeto, quando e com qual resultado. Excluir segredos e respostas brutas do chat, memória, quadro, notificações, banco do Awikabot, logs e backups comuns. Depois de restaurar, exigir nova autorização.

O provedor e o conector precisam acessar a credencial para autenticar a operação. O objetivo é impedir o acesso do modelo e das ferramentas que ele controla. Comprometimento da máquina que hospeda o cofre, abuso de uma ação já autorizada e uma senha digitada diretamente em conversa são riscos distintos.

## Provas antes de habilitar

| Cenário com credencial fictícia | Resultado exigido |
| --- | --- |
| Consulta permitida | Uma chamada ao projeto autorizado e somente o estado volta ao bot |
| Troca de bot, ambiente, recurso, operação ou parâmetros | Nenhuma chamada externa |
| Duas tentativas simultâneas com autorização única | No máximo uma chamada |
| Pedido vencido, negado ou revogado durante a espera | Ação bloqueada até nova autorização humana |
| Provedor devolve um segredo no corpo, no erro ou em um redirecionamento | Nenhum trecho chega ao motor ou a registros públicos |
| Turno com terminal aprovado em ambiente descartável | Sem acesso ao segredo, aos volumes de controle ou a uma identidade que possa conceder acesso |
| Rotação, restauração e disparo agendado | Concessões antigas inválidas, sem execução automática indevida |

Os testes em `cliente/src/expo/testes.rs` exercitam as reservas, a troca de credencial, a revogação e o HTTP em loopback. Os testes `cofre_expo` do app exercitam o cofre nativo e a janela com dados fictícios.

Em 12/12/2026, o pacote de teste 0.1.16 instalado no Windows Sandbox sem rede persistiu a conexão local ao reiniciar. A consulta autorizada falhou sem oferecer envio. O Revisor não recebeu o acesso reservado a outro bot. Após revogar e reabrir, o formulário voltou vazio. Um novo cartão expirou e a digitação seguinte não alterou o rascunho. O bot da conversa recebeu zero mensagens. A busca pelo marcador fictício em texto claro não o encontrou nos rascunhos decifrados, nos arquivos de dados do servidor ou na saída padrão e de erro. O ensaio leu os rascunhos antes de desparear e os arquivos do servidor depois de encerrá-lo.

## Consulta ao serviço real sem token no cofre

Em 12/12/2026, o cliente GraphQL da CLI EAS autenticada executou a consulta do desktop em um projeto de teste vazio. O ID conferiu e a lista de builds veio vazia. A leitura independente por `eas build:list --limit 1 --json --non-interactive` confirmou o resultado. Nenhuma compilação foi iniciada. A mesma consulta sem credencial retornou HTTP 200 com recusa de autorização. O leitor do desktop identificou a recusa na resposta real.

Um teste temporário reproduziu o resultado mínimo da CLI em loopback para o conector Rust. O Gerenciador de Credenciais do Windows usou um item exclusivo com valor fictício. A conexão foi reaberta, a troca de bot e uma segunda tentativa sem nova autorização foram bloqueadas e a revogação local preservou o pareamento. O teste enviou pelo cliente apenas a frase de estado ao bot escolhido. O servidor rodou em Podman sem privilégios no Ubuntu, com dados em memória, sem acesso à rede externa e com motor simulado. A conversa do Revisor permaneceu vazia. Após desparear, o item do cofre estava vazio.

A sessão da CLI permaneceu no computador do teste. A consulta autenticada do desktop com um token real guardado no cofre continua pendente. Para essa etapa, usar um projeto descartável e um token temporário [limitado à conta de teste](https://docs.expo.dev/accounts/programmatic-access/). O limite do token se aplica à conta e à função escolhidas. O conector restringe a consulta ao projeto indicado. Nunca usar o login da CLI como token do cartão.

Referências de projeto da OWASP sobre [gestão de segredos](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html) e [segurança de agentes](https://cheatsheetseries.owasp.org/cheatsheets/AI_Agent_Security_Cheat_Sheet.html).
