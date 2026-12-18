# Um contêiner por turno de motor

Modo experimental do servidor em Linux, disponível por configuração na árvore da 0.1.16. O servidor Node 24 roda na conta de serviço Linux, fora dos contêineres de turno. O Podman local roda sem privilégios. O app continua usando a mesma API e as mesmas aprovações. O compose existente mantém o modo local. Não monte um socket de Docker ou de Podman dentro dele.

## Fronteiras

| Recurso | Conversa | Tarefa | Revisor de template | Juiz ou líder sem leitura |
| --- | --- | --- | --- | --- |
| Trabalho | Pasta daquele bot | Pasta do ambiente | Pasta do ambiente só para leitura | Temporário vazio |
| Sessão da CLI | Só a do bot | Separada por bot e tarefa | Descartável | Descartável |
| Login | Só o do motor e modo escolhidos | Igual | Igual | Igual |
| Terminal | Bloqueado | Bloqueado | Bloqueado | Bloqueado |

Um bot com profissão de Revisão também recebe o trabalho só para leitura. A pasta do ambiente continua sendo um espaço comum das tarefas daquele ambiente. Arquivos deixados ali podem ser vistos por quem receber uma etapa posterior. A passagem de uma linha de memória continua sendo uma decisão separada. Os documentos completos dos perfis permanecem no servidor.

O servidor cria o plano em `isolamento.ts`. Os identificadores vêm do banco. Antes de montar as pastas, confere os nomes, os ancestrais, a ausência de redirecionamento e o caminho do trabalho. Arquivos de login precisam ser regulares, sem links adicionais. Cada montagem expõe apenas o caminho selecionado, sem submontagens. O diretório raiz do servidor, o banco, o cofre de integrações do desktop e as demais sessões não são montados.

O executor é PID 1, usuário 10001 e não recebe capacidades Linux. A imagem é somente leitura. Há diretórios temporários de uso exclusivo, limite de 256 processos, 1 GiB e prazo de uma hora por turno. A configuração `AWIKA_TURNOS_SIMULTANEOS` também vale aqui. Dimensione memória e disco para a concorrência. Acesso ao terminal continua bloqueado mesmo sem chave de API. O isolamento não coloca limite de tamanho nos arquivos que o usuário autorizou gravar no trabalho.

O processo do servidor espera a identificação do executor antes de enviar o pedido pela entrada padrão. O protocolo transporta os trechos de resposta, consultas de ferramenta (`/gancho`), chamadas tipadas da ponte Google (`/google/executar`, limitadas a 64 KiB) e uma conclusão. O gancho da CLI e o subcomando `google-executar` usam uma porta de loopback e um identificador temporário dentro do contêiner. O servidor mantém o token real do turno, os tokens OAuth (`acessos/google/tokens.json`, nunca montados) e associa cada pergunta ou ação externa ao turno real. Só a API de aparelho pode decidir um cartão. A credencial do aparelho nunca entra no executor. Uma saída inválida ou um processo encerrado com erro invalida a conclusão. Ao parar, o servidor pede a remoção pelo nome aleatório daquele turno e expira imediatamente qualquer aprovação Google pendente dele.

## Preparar um laboratório

1. Use uma conta de serviço Linux sem privilégios, com Podman rootless, mapeamento de usuários, limites de recursos e Node 24. Consulte a [referência de execução do Podman](https://docs.podman.io/en/latest/markdown/podman-run.1.html). Use dados descartáveis, fora de pastas compartilhadas. O nome absoluto da pasta de dados admite letras ASCII, números, ponto, hífen, barra e sublinhado. Reserve `/data` para o interior do executor.
2. Gere o bundle com `pnpm server:build` e a imagem com o Dockerfile de `apps/server` a partir da mesma árvore. A conta que roda o servidor precisa ter a imagem no armazenamento local. Só use uma imagem conferida. O identificador fixa o conteúdo escolhido pelo operador, sem atestar a procedência dele.
3. Configure o servidor com `AWIKA_ISOLAMENTO=podman` e `AWIKA_IMAGEM_MOTOR` igual ao identificador completo da imagem, no formato `sha256:` seguido de 64 dígitos hexadecimais minúsculos. `AWIKA_REDE_MOTOR=nenhuma` é o padrão e permite apenas ensaios sem provedor externo. `externa` usa slirp4netns sem loopback do host e exige a ferramenta no servidor. Essa escolha libera tráfego de saída e não restringe destinos a uma lista de provedores. Mantenha a API em loopback e o aviso push desligado no laboratório.
4. Configure apenas a credencial de teste necessária. As chaves entram pela tela **Motores**. Para guardar a chave do Codex, o servidor também precisa da CLI oficial no host para o login por entrada padrão. As chaves de Claude Code e Gemini chegam pela entrada padrão do executor e só entram no ambiente da CLI correspondente. O Codex recebe o arquivo de autenticação em `acessos/codex/auth.json`. Assinaturas usam só `claude/.credentials.json`, `codex/auth.json` ou `.gemini/antigravity-cli/antigravity-oauth-token` sob a raiz de assinaturas. Um arquivo de login fica montado somente para leitura. O servidor não importa o perfil pessoal do host.
5. Inicie `node apps/server/dist/server.mjs servir` na conta de serviço. A configuração exige Linux, usuário sem privilégios, Podman local sem root e imagem presente. O motor simulado é incompatível com esse modo. Claude Code e Codex precisam das configurações gerenciadas da imagem. A prova de partida do Codex continua obrigatória em cada contêiner. Um perfil padrão do Podman pode produzir uma recusa incompatível. Mantenha o driver desligado nesse caso. Para liberar o terceiro motor, siga as [condições de uso do Antigravity](motores.md#antigravity) e defina `AWIKA_MOTORES_EM_PROVA=antigravity` no servidor.

## Antigravity no Podman

Use `AWIKA_MOTORES_EM_PROVA=antigravity` apenas na instância de teste. O servidor oferece o agente no catálogo e autoriza o envio de turnos isolados a ele. Retirar a opção e reiniciar desativa esse envio enquanto o motor estiver em prova. Um servidor sem rede externa pode validar o protocolo e o cancelamento. Respostas do Google exigem rede e acesso válido.

Para a assinatura individual, a CLI oficial deve usar como `HOME` a raiz privada de assinaturas do titular. O login é feito uma vez pela própria CLI, fora dos turnos. Preserve a pasta em novas rodadas. O servidor só monta o arquivo nativo de login em leitura e não interpreta a credencial. Se a CLI precisar renovar o acesso, use a própria CLI nesse perfil. Um perfil que usa apenas o chaveiro do sistema não fornece o arquivo exigido pela montagem.

**Ubuntu com chaveiro nativo.** O [login silencioso da CLI oficial](https://antigravity.google/docs/install/) pode funcionar mesmo sem esse arquivo. Antes de solicitar a entrada novamente, confira com o próprio `agy acp` se `initialize` e `session/new` funcionam em um processo novo na mesma sessão do Ubuntu. A ausência do arquivo, sozinha, não indica falha de login. Não copie o OAuth nem monte o serviço de chaves no contêiner.

**Perfil próprio para o Podman.** Se o titular optar por uma autorização separada, use o [login oficial do ACP](https://antigravity.google/docs/ide/extensions/acp/) com `agy acp --login` em um contêiner interativo sem acesso ao chaveiro. Só nessa etapa, monte uma pasta nova, vazia e privada em `/data/.gemini/antigravity-cli` para escrita, com `HOME=/data`. No Ubuntu, essa pasta corresponde a `.gemini/antigravity-cli` sob a raiz privada escolhida. Confira se a CLI criou o arquivo de login regular, exclusivo do dono, sem exibir o conteúdo. Nos turnos seguintes, use essa raiz em `AWIKA_ASSINATURAS_ANTIGRAVITY` e monte somente o arquivo de login em leitura.

Na VM dedicada, a prova autenticada usou o servidor em `AWIKA_ISOLAMENTO=local` com `AWIKA_TERMINAL=bloqueado`, API em loopback, push desligado e pastas temporárias privadas para dados e trabalho. Esse modo usa o isolamento da própria VM. No modo Podman por turno, mantenha a exigência do arquivo da CLI ou use uma chave do Gemini configurada para esse fim. Não há troca automática entre os modos.

No modo por chave, só o processo do agente recebe `GEMINI_API_KEY`. A autenticação ACP usa `gemini-api-key`. As ferramentas do bot não recebem o valor da chave no pedido. A pasta de configuração e o diretório de abertura da sessão são temporários. Somente `conversations` persiste em `sessoes-isoladas/antigravity/<acesso>/<bot>/<conversa ou tarefa>`. Cada motor isolado inicia contexto novo ao trocar o acesso efetivo. O histórico no app permanece disponível.

## Reutilizar assinaturas

Para laboratórios descartáveis, guarde os perfis das CLIs em uma pasta persistente privada da conta de teste no Linux. Configure `AWIKA_ASSINATURAS` com essa pasta ao iniciar cada servidor. Use uma raiz exclusiva por conta e ambiente de confiança. Mantenha-a fora de compartilhamentos, repositórios, imagens e diretórios de backup. Somente o dono pode acessar a pasta (modo `0700`). O caminho deve ser absoluto, canônico, sem links, separado de `AWIKA_DADOS` e fora de `/data`.

Uma instância pode usar uma raiz comum e substituir a origem de cada motor. A variável específica tem prioridade sobre `AWIKA_ASSINATURAS`. Na ausência das duas, vale `AWIKA_DADOS`. Informe a pasta que contém o subdiretório da CLI.

| Motor | Variável opcional | Arquivo dentro da raiz escolhida |
| --- | --- | --- |
| Claude Code | `AWIKA_ASSINATURAS_CLAUDE` | `claude/.credentials.json` |
| Codex | `AWIKA_ASSINATURAS_CODEX` | `codex/auth.json` |
| Antigravity | `AWIKA_ASSINATURAS_ANTIGRAVITY` | `.gemini/antigravity-cli/antigravity-oauth-token` |

Se o Claude e o Codex já usam a pasta comum, basta definir também `AWIKA_ASSINATURAS_ANTIGRAVITY` para a pasta privada do Google. Mantenha os perfis onde as CLIs os criaram. Cada raiz configurada passa pela mesma validação na partida. O servidor confere a escolhida novamente antes de montar o login. Se a pasta perder a proteção ou o login faltar, o turno falha sem procurar outra conta. A tela Motores consulta os metadados do arquivo escolhido para cada um dos três motores. As chaves de API continuam em `AWIKA_DADOS/acessos`. O trabalho, as sessões dos bots e o banco de cada instância continuam sob `AWIKA_DADOS`.

Na conta do serviço, com as CLIs instaladas e sem variáveis de chaves de API, confira os perfis existentes antes de iniciar uma rodada. Os comandos abaixo não abrem a tela de entrada.

```sh
CLAUDE_CONFIG_DIR="${AWIKA_ASSINATURAS_CLAUDE:-${AWIKA_ASSINATURAS:-${AWIKA_DADOS:?}}}/claude" claude auth status >/dev/null 2>&1
CODEX_HOME="${AWIKA_ASSINATURAS_CODEX:-${AWIKA_ASSINATURAS:-${AWIKA_DADOS:?}}}/codex" codex login status >/dev/null 2>&1
```

Verifique o código de saída de cada comando. Se o acesso faltar, suspenda os testes daquele motor e conserve a pasta. A limpeza dos testes remove apenas os dados descartáveis. A remoção do perfil de assinatura é uma operação separada.

A manutenção da credencial acontece pela CLI oficial fora dos turnos, com os executores parados. O próximo contêiner monta o arquivo atual de sua assinatura em modo de leitura. A [operação de conta do Codex](https://developers.openai.com/codex/app-server/) permite solicitar a renovação com `account/read` e `refreshToken: true` para o login gerenciado do ChatGPT. A resposta contém dados da conta e deve ser descartada após a conferência. A [consulta de estado do Claude](https://code.claude.com/docs/en/cli-reference) confirma a presença do login. Uma resposta positiva, sozinha, não demonstra renovação.

## Renovação automática antes do uso

A opção `AWIKA_RENOVAR_ASSINATURAS=sim` exige Podman, `AWIKA_REDE_MOTOR=externa` e pelo menos uma raiz de assinaturas separada. O padrão é `nao`. Atualize servidor e imagem juntos. Só entram na manutenção as assinaturas com raiz explicitamente configurada. Chaves e perfis dentro dos dados continuam no caminho anterior.

1. Reserve cada pasta privada para uma única instância e para a CLI oficial correspondente. A raiz e o diretório da CLI devem ser exclusivos do dono, normalmente 0700. O arquivo deve ser regular, exclusivo, sem links adicionais e normalmente 0600. Mantenha configurações, plugins e outros dados pessoais fora desses perfis dedicados.
2. No primeiro uso de uma assinatura após a partida, uma CLI em contêiner separado recebe a pasta do próprio perfil em escrita para poder substituir o arquivo. Esse contêiner não recebe o banco, sessões dos bots, trabalho, texto do pedido ou entrada interativa. A saída externa se limita a uma classificação. Há limites de 25 segundos para a CLI, 40 para o contêiner e 50 para o cliente Podman.
3. Os turnos aguardam juntos a consulta do seu motor. Cancelar um deles preserva os demais. Após a consulta, cada turno recebe apenas o arquivo atual em leitura. Não se inicia manutenção durante o uso da mesma assinatura. Uma falha da consulta impede o envio da tarefa e admite nova conferência após um minuto ou após a substituição do arquivo. A aplicação nunca repete uma tarefa por conta própria.
4. Reabra **Motores** ou clique em **Atualizar** para ler o estado. Essa leitura não chama nenhum provedor. A evidência do último uso fica em memória e perde validade na troca do arquivo ou no reinício. Quando for preciso autorizar novamente, pare a instância e use a CLI oficial no perfil dedicado. Preserve o diretório e mantenha os códigos fora da conversa.

| Motor | Operação sem mensagem ao modelo | Intervalo mínimo após consulta bem-sucedida |
| --- | --- | --- |
| Claude Code | `claude --debug-file=<temp> --setting-sources=user auth status --json` deixa a CLI tentar renovar quando necessário. Se o log efêmero registrar falha de renovação OAuth ou recusa `401` do perfil, ou se `.credentials.json` mudar (reconfirmado com nova leitura de `auth status`), a manutenção devolve `indisponivel` ou `recusado` sem ler o conteúdo da credencial e sem liberar turno `:ro` com token vencido. O prazo informado em `loginExpiresAt` gera aviso nos últimos dez dias. | 2 minutos |
| Codex | O app-server usa `account/read` para a conta ChatGPT gerenciada. Pede renovação explícita apenas se o arquivo tiver pelo menos 12 horas. | 12 horas |
| Antigravity | `agy models` consulta a lista de modelos pela CLI com o login salvo. A CLI decide se atualiza a credencial. | 10 minutos |

Os intervalos limitam consultas no uso normal. Não há relógio de manutenção quando o servidor está ocioso. Uma recusa de login no turno reduz a espera até a próxima consulta para no máximo um minuto. A [validade do login da Anthropic](https://code.claude.com/docs/en/authentication) pode terminar mesmo com uso frequente. Nem o código de saída de `auth status` nem uma modificação do arquivo comprovam por si só que o serviço aceitou a conta.

Para repetir a prova de expiração natural, aguarde a validade normal do token de acesso. Sem alterar o relógio ou ler o conteúdo, compare data de modificação e inode antes e depois da manutenção, confira a resposta de um turno fictício e repita em novo processo. Se o arquivo não mudar, registre apenas o reuso.

## Ensaio de equipe com três motores

Use dados fictícios em uma instância descartável com as assinaturas já configuradas. O ensaio consome uso real das contas. Na rodada de 12/12/2026, a API ficou em loopback e o terminal dos bots permaneceu bloqueado.

1. Configure três turnos simultâneos, crie um canal sem líder e defina a sequência Agendador → Analista (Codex) → Redator (Antigravity) → Revisor (Claude Code). A primeira etapa é local. Grave um limite de 50 em uma linha da memória do Redator e um marcador de controle em outra.
2. Inicie conversas em paralelo com os três especialistas, cada um com um identificador fictício distinto. Peça a prévia da equipe por função. Confira que o envio com ordem divergente e o compartilhamento com versão antiga recebem 409 sem criar tarefas.
3. Peça o saldo de quatro caixas de 15 peças, com saída de oito. Autorize apenas a linha do limite para o Revisor. Reenvie com a mesma chave e confira que o pedido continua único. O Analista deve obter 52, o Redator deve usar o saldo na etiqueta e o Revisor deve indicar que está acima do limite sem revelar a linha.
4. Reinicie o servidor e confira o perfil e o histórico. Repita o mesmo pedido com nova chave, sem compartilhar memória. O Revisor deve validar a etiqueta sem aplicar o limite anterior. Confira dois pedidos distintos no Kanban, quatro etapas em cada um e zero tokens nas etapas locais.
5. Verifique que as conversas ficaram intactas e peça os identificadores sem repeti-los. Confira as sessões originais e as seis sessões de tarefa isoladas. Observe as montagens do trabalho, da sessão e do login em leitura, sem imprimir credenciais.
6. Para comparar com a escolha manual, habilite o Claude como líder e peça só a sugestão de equipe. O servidor aguarda até 20 segundos. O cliente desktop dá 30 segundos à requisição. Confira a ordem, a ausência de novas tarefas e o histórico. Volte a deixar o canal sem líder.

## Limites operacionais

O processo da CLI precisa do seu login ativo. A montagem somente para leitura impede alterar o arquivo, mas a CLI ainda pode lê-lo. A imagem, os drivers e o provedor são partes de confiança. A pessoa continua decidindo cada gravação permitida no trabalho. O modo não libera comandos de terminal com credenciais.

As conversas novas da CLI ficam em `sessoes-isoladas/`, por motor, acesso, bot e tarefa. A conversação visível permanece no banco. Para migrar um backup do Compose para esse formato sem alterar a cópia original, use `deploy/migrar-isolado.sh` ([backup e restauração](backup-e-restauracao.md#sessões-isoladas-no-linux)) e restaure o `.tar` gerado com `restaurar.sh --isolado`. Configure o [backup diário do servidor isolado](backup-e-restauracao.md#sessões-isoladas-no-linux) com `nome=podman:/caminho/absoluto` e use `restaurar.sh --isolado` no mesmo caminho de dados. A limpeza de contêineres é independente da retenção de sessões. Ver [limitações e evidências](limitacoes.md).

No ensaio com dados fictícios e o servidor parado, `backup` e `conferir-banco` produziram e validaram a cópia do banco. O teste recuperou `trabalho/` e `sessoes-isoladas/` no mesmo caminho absoluto, rejeitando links, logins e o marcador de controle. O banco restaurado passou por `revogar-todos` e `desligar-rotinas` antes da partida. O aparelho anterior perdeu acesso. Foi preciso parear de novo e fornecer as chaves fictícias novamente. As duas CLIs retomaram as próprias conversas. Essa prova não cobre mover os caminhos, segredos que uma pessoa escreveu em uma conversa ou renovação de assinatura.
