# Desktop: base, cliente, janela e conversa

Em **Motores**, o botão **Atualizar** refaz somente a leitura dos acessos. A busca preserva os campos de chave dos motores que continuam na lista. O cliente chama de login salvo a indicação `conectada` recebida sem evidência de uso, inclusive em servidores antigos. Com [manutenção no Podman](isolamento-motores.md#renovação-automática-antes-do-uso), `estadoLogin` diferencia consulta em andamento, uso confirmado, recusa, indisponibilidade e prazo do Claude. A tela destaca os avisos. A conferência da CLI acontece quando uma assinatura é usada.

Para quem vai mexer em `apps/desktop`. As invariantes que valem para qualquer tarefa estão no [`AGENTS.md`](../AGENTS.md); aqui fica o que é só desta área e o texto completo das regras que lá aparecem resumidas.

O resto do desktop tem doc próprio:

| Assunto | Doc |
|---|---|
| bandeja do Windows, barra de menus do macOS, abrir com o sistema | [`desktop-bandeja.md`](desktop-bandeja.md) |
| quadro de tarefas e templates | [`desktop-quadro.md`](desktop-quadro.md) |
| rascunhos, na memória e no disco | [`desktop-rascunhos.md`](desktop-rascunhos.md) |
| atualização | [`desktop-atualizador.md`](desktop-atualizador.md) |
| executável de distribuição, instalador, assinatura, licenças, QA no Sandbox | [`desktop-instalador-e-qa.md`](desktop-instalador-e-qa.md) |
| pacote do macOS | [`desktop-pacote-macos.md`](desktop-pacote-macos.md) |
| release | [`release-desktop.md`](release-desktop.md) |

## Comandos

Na raiz, use os comandos abaixo. O `scripts/cargo-desktop.mjs` chama o Cargo em `apps/desktop`, onde ficam a versão do Rust e a configuração do Windows. O comando `cargo` com apenas `--manifest-path` a partir da raiz deixa de carregar `.cargo/config.toml` do desktop. Isso gera variantes de dependências sem `+crt-static`.

| Comando | O que faz |
|---|---|
| `pnpm desktop:build` | compila o app em debug |
| `pnpm desktop:run` | abre o app |
| `pnpm desktop:check` | confere todos os alvos do workspace |
| `pnpm desktop:fmt` e `pnpm desktop:clippy` | conferem a formatação e tratam avisos de lint como erros |
| `pnpm desktop:test` | executa `pnpm server:build` e os testes do workspace com o motor simulado |

Cada checkout usa seu próprio `apps/desktop/target`, mesmo se o ambiente apontar para outra pasta. No Windows, os atalhos retiram do processo filho `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS` e `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS` para manter as opções do projeto. O ambiente da sessão permanece intacto.

No ensaio da janela em uma VM Windows sem a árvore de compilação, o executável de desenvolvimento tentou carregar os shaders do caminho original da GPUI e falhou na abertura. Para essa prova local, em `apps/desktop`, `cargo build --locked -p awikabot-desktop --config "profile.dev.package.gpui_windows.debug-assertions=false"` incorporou os shaders e manteve o app no perfil de desenvolvimento. Use um `AWIKA_COFRE_DE_PROVA` próprio na VM. O executável serve só para o ensaio isolado. A distribuição continua seguindo o roteiro de pacote.

Depois do ensaio, revogue os pareamentos do servidor de teste. Confira a remoção do item exato do cofre de prova na mesma sessão interativa que abriu a janela. Na VM Windows em 13/12/2026, a consulta via SSH contou zero enquanto a sessão gráfica ainda via uma entrada. Preserve as aspas no nome com espaços ao chamar o `cmdkey`, como em `scripts/desktop-prova-visual.ps1`, e confira a ausência do item após a exclusão.

Os scripts de pacote, QA e release abaixo partem de `apps/desktop`.

| Comando | O que faz |
|---|---|
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/empacotar.ps1` | compila o executável de distribuição do Windows, confere, junta as licenças e monta o instalador; com `-Assinar <impressão digital>`, assina |
| `bash distribuicao/macos/empacotar.sh [pasta]` | num Mac ou na máquina macOS da CI: compila o app universal, monta o `awikabot.app` e o `.dmg` e confere; assinatura ad hoc, sem notarização |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/qa-sandbox.ps1` | confere o instalador no Windows Sandbox: instala, abre, atualiza, desinstala; com `-Anterior <pasta>`, parte também da versão publicada e atualiza para o pacote |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/conferir-candidato.ps1` | conferências do commit de onde um pacote vai sair; grava a evidência em `relatorios/release` |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/conferir-artefatos.ps1` | só passa um pacote que pode ser publicado: assinado, com hashes e versões batendo |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/publicar-rascunho.ps1 -Ensaio` | confere pacote, evidências e GitHub para a publicação e não envia nada; sem `-Ensaio`, cria o release em rascunho |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/aprovar.ps1 -Versao <x.y.z> -Ensaio` | confere o rascunho contra as evidências e não publica; sem `-Ensaio`, só o titular roda |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/testes/testar-publicacao.ps1` | testa os dois scripts acima com um `gh` de mentira, um defeito por vez |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/ver-atualizacao.ps1 -Anterior <pasta> -Clicar` | depois de publicar: num Windows Sandbox com rede, instala a versão anterior, abre o app, clica em "Baixar" e em "Instalar e reabrir" e diz, pelo que muda no disco e no registro, se ele se atualizou para a última versão pública. Sem `-Clicar`, os cliques são de uma pessoa. Com `-AteAConsulta`, para quando o app registra a consulta |
| `powershell -ExecutionPolicy Bypass -File distribuicao/windows/testes/testar-ver-atualizacao.ps1` | testa, sem abrir o Sandbox, o julgamento do histórico da atualização, as recusas da pasta de `-Anterior`, a guarda dos dois roteiros de dentro do Sandbox e a leitura da lista de releases em páginas |

O roteiro de release do desktop, etapa por etapa, está em `docs/release-desktop.md`.

## Cache do Cargo no Windows

O `pnpm desktop:test` mostra um resumo após os testes bem-sucedidos no Windows. A partir de 12 GB de tamanho aparente de `target/debug`, aparece um aviso. A soma inclui nomes diferentes para o mesmo arquivo. O espaço físico pode ser menor.

| Comando na raiz | Efeito |
|---|---|
| `pnpm desktop:cache` | lista candidatos, motivo e tamanho. Use após uma mudança de versão ou uma falha do linker |
| `pnpm desktop:cache -Resumo` | mostra apenas os totais |
| `pnpm desktop:cache -Limpar -WhatIf` | simula a remoção |
| `pnpm desktop:cache -Limpar` | com o Cargo parado, reavalia e remove apenas os candidatos |

O prazo padrão é de sete dias desde a última gravação. Por exemplo, `-Dias 14` exige duas semanas. A idade sozinha nunca autoriza a remoção. O script examina apenas arquivos diretamente em `target/debug/deps`.

- Para binários de teste e bibliotecas, exige uma variante correspondente com `+crt-static` do mesmo alvo, perfil, compilador e conjunto de recursos. Nos pacotes locais, só considera versões anteriores à do workspace com outra compilação da versão atual. A versão vem do `.d` do cliente, associado ao teste pelas marcas do Cargo em `.fingerprint`. Nas dependências externas, só considera variantes sem opções de compilação.
- Para objetos `.rcgu.o` do app e dos testes locais, o `.d` precisa identificar o executável e não pode citar objetos desse tipo. O executável e seus símbolos (`.pdb`) devem ser mais novos que todos os objetos do grupo. Se ambos faltarem, o script exige que o Cargo tenha registrado uma falha do linker para o mesmo teste e hash depois de gerar os objetos.
- Um objeto recente ou com link protege o grupo inteiro do mesmo alvo e hash. Isso preserva objetos ainda ligados ao cache incremental. O script nunca remove objetos de `build`, de `incremental` ou de outras subpastas.

Ficam preservados o executável de debug, os símbolos atuais, `incremental`, arquivos com links, dados de distribuição e evidências. Marcas ausentes ou incompatíveis podem deixar sobras. Uma mudança no formato interno do Cargo ou nos nomes gerados pelo rustc exige rever a identificação.

O diagnóstico usa `scripts/limpar-cache-desktop.ps1`. A suíte `node --test scripts/desktop.test.mjs` exercita a limpeza em cópias descartáveis no Windows. Para preservar o incremental, evite `cargo clean` como rotina.

## Base

- **Desktop em Rust**: `apps/desktop` tem o próprio `Cargo.toml`, `Cargo.lock` e `rust-toolchain.toml`; o pnpm não enxerga essa pasta. A GPUI vem do repositório do Zed, fixada num commit, porque o crate publicado está parado: `gpui`, `gpui_platform` e o patch do `async-task` sobem juntos. A referência de uso da GPUI são os exemplos dela nesse mesmo commit.
- **Cargo em worktree**: num worktree, o Cargo usa a pasta de build do próprio worktree. O apoio de testes do cliente guarda, ao compilar, o caminho do pacote do servidor. Com a pasta de build de outra cópia do repositório, o Cargo dá por em dia uma biblioteca com o caminho errado, e os testes de contrato falham com "falta o pacote do servidor" quando essa cópia some. O conserto é `cargo clean -p awikabot-cliente -p awikabot-desktop`.
- **Uma versão do desktop, num lugar só**: `[workspace.package]` em `apps/desktop/Cargo.toml`. O `build.rs` do app a grava no executável do Windows, junto com o ícone e a descrição, e o build de distribuição para se a do executável divergir. O ícone é gerado por `apps/desktop/crates/app/recursos/gerar-icone.mjs` e versionado ao lado dele.
- **Um desenho de ícone, três geradores**: o desenho está em `scripts/icone.mjs`, descrito por formas, e só ele sabe as medidas e as cores. O gerador do desktop grava o `.ico`; o do macOS, `apps/desktop/distribuicao/macos/gerar-icone.mjs`, grava o `.icns`, com o quadrado na grade dos ícones de app do macOS, e a imagem do ícone na barra de menus (`crates/app/recursos/barra-de-menus.png`); o do celular, `apps/mobile/assets/gerar-icones.mjs`, grava os PNG do iOS, as camadas do Android e a imagem de abertura. Mudou o desenho, rodam-se os três e versiona-se o que saiu; os arquivos gerados nunca são editados à mão. A cor de fundo do ícone do Android está no `app.json` e é a mesma `FUNDO` do desenho.
- **Do termIAX, só o visual**: o tema escuro do desktop repete os valores do termIAX (`apps/desktop/crates/app/src/tema.rs`). Nenhum arquivo nem trecho de código dele entra neste repositório, que é público. O tema claro tem valores daqui. `tema.rs` é o único módulo com cor literal, e o teste dele confere o contraste do texto sobre cada fundo nos dois temas.
- **Cor do bot: seis nomes no contrato, o tom em cada app**: a lista é `CORES_DE_BOT`, no core, e o servidor só grava uma cor dela, ou nenhuma, que é a automática, tirada do id do bot (`cor_do_bot.rs`). Na resposta, a cor é texto, não enum: uma cor nova não derruba a lista de bots de um app antigo, que mostra a automática. O tom de cada cor fica no tema do desktop (`tema.rs`), na mesma ordem de `ORDEM`, e o teste confere essa ordem contra a linha do contrato. Acrescentar uma cor é acrescentar no fim da lista, com o tom nos dois temas. A edição só manda a cor quando ela muda: o celular, que não tem a escolha, e o desktop aberto num bot com uma cor que ele não conhece não a apagam.

## Cliente e sessão

O `CofreDoSistema` serializa leituras, gravações e exclusões nativas dentro do processo. A trava dura uma chamada e termina antes de qualquer consulta externa. No Windows, com dois itens de teste distintos em paralelo, a autorização do Expo falhou em duas de 24 rodadas antes do ajuste. Depois do ajuste, os dois testes passaram juntos em 100 rodadas. O teste usa dados fictícios e apaga os próprios itens ao encerrar. A trava não coordena outros programas.

O [cofre de integrações](cofre-integracoes.md) fica no cabeçalho da conversa. A janela `janela/expo.rs` ocupa a tela toda e expira sem devolver o foco ao chat. Em `cliente/src/expo.rs`, só o conector lê o token do Expo do item nativo da sessão. O cartão guarda os metadados e uma marca privada da versão da credencial. A consulta consome a reserva antes da rede e confere de novo o vínculo ao terminar. Apenas a pessoa envia o estado filtrado pela rota normal de conversa.

A tela **Integrações Google** (`janela/google.rs`, estado puro em `cliente/src/google.rs`, receptor loopback efêmero em `cliente/src/oauth_loopback.rs` e rotas em `cliente/src/api/google.rs`) abre pelo botão **Google** (`abrir-integracoes-google`, que destaca `Google (N)` quando há aprovações externas pendentes) no cabeçalho da conversa ou por **Integrações Google** (`motores-integracoes-google`) dentro de **Motores**, ocupando o painel central (entra em `com_algo_por_cima`, fecha com Esc e cede lugar às demais telas). Mostra o estado da conta e dos seis serviços, exibe a prévia exata dos escopos antes do consentimento OAuth, abre um receptor loopback efêmero em `127.0.0.1` para concluir o código OAuth automaticamente (mantendo o campo mascarado como alternativa manual), permite ativar leitura e escrita separadamente por serviço e por bot (sinalizando os serviços ativos do bot no cabeçalho da conversa via `bot-servicos-google`), recebe aprovações externas ao vivo por SSE (`google_aprovacao_pedida`/`google_aprovacao_resolvida`, com aviso do sistema levando só o nome do bot quando a janela está fora da frente) e oferece desconexão imediata.

- **Cliente do desktop sem interface**: endereço do servidor, pedidos, fluxo de eventos e as regras da conversa, dos pedidos de aprovação e do formulário de bot ficam em `apps/desktop/crates/cliente`, sem GPUI, com teste. `tests/contrato.rs` roda esse cliente contra o servidor de verdade; rota ou evento novo que o desktop consome ganha um caso ali.
- **Sessão do desktop no cofre do sistema**: o token do computador fica no Gerenciador de Credenciais do Windows ou nas Chaves do macOS (`cofre_do_sistema.rs`), nunca num arquivo. A sessão só vale depois de guardada; se o cofre recusar, o token é revogado no servidor. Ao sair, o cofre é esvaziado antes de qualquer outra coisa. O "Desparear" guarda à parte o desfecho do cofre e o da revogação no servidor (`despareamento.rs`, no cliente): se o cofre não se esvaziou ou o servidor não confirmou, a tela de pareamento diz que o acesso deste computador pode continuar valendo e oferece "Tentar de novo", que repete só o que falhou. A credencial para revogar de novo fica só na memória. O que volta do cofre passa de novo pela regra do endereço.
- **Mesma regra do 401 no desktop**: todo pedido volta com a credencial que o fez; o resultado só vale se ela ainda for a da sessão atual, e só a recusa do token pelo servidor desfaz o pareamento. Resposta de proxy e servidor fora do ar mantêm a sessão.

## Janela e testes

O servidor de teste do Rust guarda a pasta desde a criação, inclusive se o Node falhar ao iniciar. Ao sair, encerra o processo e espera por ele antes de remover a pasta. Os testes de publicação e de atualização do Windows removem as próprias áreas no `finally` com `testes/temporarios.ps1`. Tanto o Rust quanto o PowerShell repetem a remoção em caso de bloqueio temporário e avisam se a falha persistir.

- **Lateral em janelas baixas**. Com menos de 540 pontos de altura, a barra aberta reduz os espaçamentos, coloca “Motores” e “Desparear” lado a lado e mostra até dois ambientes antes de rolar. A lista de bots e a de ambientes rolam separadamente. A barra recolhida continua igual.
- **Isolamento dos testes de contrato e janela**. Cada tentativa de `ServidorDeTeste` cria uma pasta exclusiva. Antes de consultar a saúde, o teste espera o próprio Node anunciar que está ouvindo na porta escolhida. Se a mensagem de partida mudar em `apps/server/src/main.ts`, ajuste também a conferência em `servidor_de_teste.rs`. O teste `uma_api_ja_saudavel_na_porta_nao_passa_pelo_servidor_do_teste` força a disputa pela mesma porta.

- **Janela testada pelo teclado e pelo mouse**: os testes de `janela.rs` digitam, apertam teclas e clicam nos botões de verdade pelo apoio de testes da GPUI, contra o servidor de verdade. Botão novo ganha um nome de teste (`debug_selector`) e um teste que clica nele. O que só a tela mostra, como quebra de linha e encaixe, é conferido com `scripts/desktop-prova-visual.ps1` no Windows e com `scripts/macos/prova-visual.sh` no macOS, na CI. As duas clicam por coordenada, as mesmas na área de dentro da janela: mudou o desenho da tela, conferem-se as duas.

## Campo de texto e formulário

- **Texto do campo sem interface**: o que cada tecla faz com o texto (cursor, seleção, limite, desfazer) fica em `apps/desktop/crates/app/src/edicao.rs`, sem GPUI, com teste. `campo.rs` só liga teclas, mouse e área de transferência a isso e desenha. O limite conta caracteres, como o esquema do contrato. Na área de texto, Home e End vão pela linha da tela: as quebras vêm do texto desenhado, e onde a linha começa e termina é regra de `edicao.rs` (`inicio_da_linha_da_tela`, `fim_da_linha_da_tela`). A posição de uma quebra é o fim de uma linha e o começo da outra, e o campo lembra qual das duas o cursor ocupa (`depois_da_quebra`): a GPUI a desenharia sempre no fim da de cima. O arrasto que começou no campo é ouvido na janela inteira, e com o mouse fora do campo o texto rola sozinho. O cursor pisca no ritmo do sistema, só no campo com o teclado e com a janela na frente, e não pisca para quem desligou o piscar no Windows.
- **Validação do bot em dois lugares**: a regra do formulário existe no celular (`formulario-bot.ts`, pelo esquema do contrato) e no desktop (`formulario_bot.rs`, à mão), e os dois testam contra a mesma tabela, `packages/core/casos/bot-entrada.json`. Mudar a regra é mudar o esquema, a tabela e o lado em Rust.

## Conversa e cartão

- **Identificação do bot**. A lateral mostra a especialidade ou o motor abaixo do nome até haver uma resposta ou aprovação em andamento. O emblema identifica a função. Cada uma das seis cores tem um mascote com silhueta própria. O cabeçalho reúne o retrato, a atividade e o motor com o modelo configurado. Os nomes vêm do catálogo, buscado ao entrar na sessão e ao abrir o formulário. Sem catálogo, aparecem os identificadores. O retrato grande na conversa vazia só entra depois de receber o histórico e sai quando há uma tarefa ativa. O orquestrador aparece na lateral e segue uma trilha de estrelas durante a resposta. Os desenhos vetoriais usam as cores do tema em `desenho.rs` e `desenho/mascotes.rs`.
- **Leitura da conversa**. A pergunta fica à direita, com até 86% da largura da coluna, e a resposta usa a coluna inteira. A mensagem em andamento troca a animação por um aviso de pausa apenas quando há um pedido pendente com o id daquela mensagem. Isso vale também na tarefa aberta. Na conversa do bot, cada item continua sendo um filho direto da lista para preservar a posição de leitura e a navegação até o cartão.

- **No desktop, resposta atrasada não desfaz o que o fluxo já trouxe**: uma página do histórico e o aceite de um envio podem chegar depois de um evento mais novo que eles. Por isso nada troca a conversa inteira: a página entra mensagem por mensagem (`aplicar_pagina_recente`, em `crates/cliente/src/conversa.rs`), e a mensagem que terminou não volta a `em_andamento`. O aceite de um envio só marca o bot como respondendo se o turno daquela resposta ainda não terminou (`TurnosTerminados`). É a mesma regra do celular (`apps/mobile/src/lib/conversa.ts`). A lista de bots segue a regra da lista de pedidos de aprovação (`crates/cliente/src/lista_de_bots.rs`): a busca guarda a revisão da lista antes do pedido; se um evento ou a resposta de um pedido do app a mudou no meio, a lista que chega só acrescenta o bot desconhecido, não tira nem troca nada, não mexe na seleção, e a busca é refeita.
- **No desktop, a conversa só desce sozinha com a pessoa no fim**: o que chega mexe na rolagem só se ela estava no fim, pelo último desenho (`acompanhar_o_fim`, em `janela.rs`); quem lê mais acima continua onde estava, e o botão de descer, "Ir para o fim", vira "Novas mensagens". Abrir uma conversa e enviar uma mensagem levam ao fim. A conversa colada no fim continua nele quando a área dela muda sem a pessoa rolar, como o aviso que entra abaixo dela ou o campo que cresce (`manter_no_fim`, a cada desenho que a mostra, na do bot e na da tarefa aberta). Sem isso, o botão de descer aparecia por cima do último item, que na conversa de um bot ocupado é a linha da tarefa com o "Abrir a tarefa". Um pedido de rolar até um item, como o do Tab até o cartão, vale sobre essa regra.
- **No desktop, a recusa de um envio é do bot que o recebeu**: a recusa do servidor, como o limite de turnos (`limite_de_turnos`) ou o bot ainda respondendo, a falha de rede e o envio sem confirmação no prazo ficam em `avisos_de_envio`, pelo id do bot (`ao_enviar`, em `janela.rs`), e só aparecem embaixo da conversa dele (`aviso-do-envio`). Trocar de bot não leva a recusa à conversa do outro; de volta ao bot recusado, ela continua à vista enquanto o texto estiver no campo. Sai quando um envio novo a esse bot começa ou quando o campo dele fica vazio. O aviso da sessão (`aviso`, `aviso-da-sessao`) fica para o que vale em qualquer conversa: o ambiente apagado em outro aparelho, a falha ao acompanhar o servidor em tempo real, o pedido de aprovação que já tinha sido resolvido e as falhas de busca, de parar e de decidir. Teste: `a_recusa_pelo_limite_de_turnos_fica_so_na_conversa_do_bot_recusado`, com o servidor numa vaga só (`AWIKA_TURNOS_SIMULTANEOS=1`, por `ServidorDeTeste::subir_com`).
- **No desktop, a decisão é no cartão**: o cartão mostra o pedido inteiro, e só os botões dele aprovam ou negam. O aviso do sistema não leva o conteúdo do pedido nem botões: só diz qual bot espera, e o clique abre a conversa do bot, ou a tarefa, quando o pedido é de tarefa. Há um segundo aviso, o da tarefa cuja revisão parou na pessoa ("<bot> espera a sua revisão"), com as mesmas regras de quando sai e de quando é recolhido; o clique nos dois segue o caminho do clique na lista "Precisa de você" (ver [`desktop-quadro.md`](desktop-quadro.md)). Os dois botões de cada cartão pendente entram no percurso do Tab, depois dos campos, na ordem da tela, com o foco à vista; Enter e Espaço acionam só o botão em que o teclado está, e o id do pedido vai preso ao botão. Quando esse botão some, o teclado volta ao campo de mensagem, ou à janela, onde não há campo (a tarefa aberta): nunca passa sozinho ao botão de outro cartão. O cartão de um pedido de tarefa só tem botões na tarefa aberta, intercalado na conversa dela; na conversa do bot ele não é desenhado (ver [`desktop-quadro.md`](desktop-quadro.md)). Ele só sai com a janela fora da frente, e é recolhido quando o pedido se resolve ou a pessoa volta ao app. "Na frente" é a janela ativa e à mostra (`esta_na_frente`, em `janela.rs`): no Windows, o clique no botão da barra de tarefas ativa a janela minimizada antes de restaurá-la, e recolher o aviso nesse meio tempo faz o Windows perder a restauração (ver `limitacoes.md`).

A busca dos pedidos pendentes, com as mesmas esperas do celular, está em [`aprovacoes.md`](aprovacoes.md).

## Profissão do bot

Na conversa de um especialista, o desktop sugere **Delegar** quando o primeiro verbo indica outra função. Escrever “Revise esta nota” para o Redator, por exemplo, oferece o Revisor. A regra local em `profissao.rs` reconhece pedidos diretos de revisão, redação, pesquisa, análise e programação, com ou sem “por favor”. Se não reconhecer o verbo ou se a especialidade já for a do bot, o envio segue como de costume. Agendamentos continuam no fluxo de rotinas.

Enter e o botão abrem a [escolha da equipe](desktop-quadro.md#especialistas-no-canal-e-kanban-geral). **Enviar a este bot** confirma uma exceção e mantém os limites de ferramentas da profissão. Esc, editar o rascunho ou trocar de bot desfaz a escolha. Um clique atrasado em **Delegar** não dispara a conversa.

Em **Novo bot** ou **Editar**, escolha a profissão. Cada base traz um símbolo no avatar, um título editável, a lista de ferramentas e um texto inicial. **Importar .md** lê um arquivo UTF-8 no computador e preenche a skill. O servidor só recebe o texto ao salvar. A base personalizada começa com permissão de leitura. **Sem profissão** mantém o comportamento anterior para bots sem perfil.

O campo **MEMORY.md** é editado pela pessoa. Use uma preferência ou decisão por linha. As escolhas em **Delegar a próxima etapa para** indicam uma função. O canal resolve quem exerce a função na equipe. O formulário mantém Salvar e Cancelar à vista durante a rolagem. O perfil completo só é lido ao editar ou selecionar uma linha no canal. A resposta de outra abertura do editor é descartada. O servidor precisa ser atualizado antes do desktop.

Para fixar a resposta de uma [skill](servidor.md#saída-declarada-na-skill), inclua uma linha por uso no **SKILL.md**, ao editar ou importar o arquivo. Por exemplo, `@saida tarefa TOTAL-{inteiro}` aceita `TOTAL-16` numa tarefa avulsa. Acrescentar `@saida canal SALDO-{inteiro}` reserva `SALDO-16` para o canal. A conversa continua livre até receber uma linha própria, como `@saida conversa SIM|NAO`. Atualize o servidor antes de usar as diretivas. Servidores anteriores tratam essas linhas como instruções comuns.
