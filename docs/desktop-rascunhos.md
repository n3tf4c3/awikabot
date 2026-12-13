# Desktop: rascunhos

Para quem vai mexer no rascunho de cada bot (`apps/desktop/crates/cliente/src/rascunho.rs`), no arquivo cifrado (`guarda_de_rascunhos.rs`, `protecao_de_dados.rs`), na conversa, na lateral ou no envio de mensagem do desktop. O resumo desta regra está no [`AGENTS.md`](../AGENTS.md); aqui está o texto completo.

O que foi visto em cada sistema, e o que só tem teste sem tela, está em [`limitacoes.md`](limitacoes.md).

## Na memória

Ao delegar da conversa para um canal, a janela copia somente o texto atual do campo, sem o histórico ou a memória do bot. O rascunho do bot permanece, inclusive depois de confirmar o pedido no canal. Editar a cópia no canal não altera o original. A prévia por função consulta o servidor sem transmitir o texto do rascunho.

- **No desktop, um rascunho por bot, e o texto só sai do campo no aceite**: `crates/cliente/src/rascunho.rs`, sem GPUI. Trocar de bot, pela lista ou pelo aviso do sistema, guarda o texto de um e mostra o do outro. O envio não esvazia o campo: recusa e falha de rede deixam o texto lá; do aceite que chega atrasado sai só o que foi enviado. Enter e o botão "Enviar" passam pelo mesmo caminho, um envio por vez para cada bot. O envio cuja resposta não chega no prazo (`ErroApi::Prazo`, à parte da falha de rede) segue a regra do celular: o texto fica, a conversa é buscada de novo, e a tela diz que não deu para confirmar.

## No disco

- **Rascunhos no disco só cifrados, e só da sessão que os escreveu**: no build de release, os rascunhos vão para `rascunhos.bin`, na pasta de dados do app (`protecao_de_dados.rs`). No Windows, eles vão cifrados pela proteção de dados do Windows, presa à conta da pessoa. No macOS, a pasta é `~/Library/Application Support/com.awikabot.desktop`, e a cifra é AES-256-GCM, da `ring`, com uma chave aleatória guardada nas Chaves, ao lado da sessão. A chave nasce na primeira gravação. Se as Chaves não respondem, nada é cifrado, e nenhuma chave nova toma o lugar da guardada, o que perderia o arquivo.

  A regra do arquivo fica no cliente, sem GPUI (`guarda_de_rascunhos.rs`). O arquivo leva o servidor e o aparelho pareado, e o de outra sessão não é lido. A gravação espera a pessoa parar de digitar (`ESPERA_PARA_GRAVAR`) e sai na hora quando o app encerra; sem rascunho nenhum, não há arquivo.

  O "Desparear" e a recusa do token pelo servidor apagam o arquivo, e o desinstalador apaga a pasta de dados inteira. O app de desenvolvimento guarda os rascunhos só na memória.

  O QA no Sandbox confere o arquivo no app instalado: pareia com um servidor de teste que roda lá dentro, com o motor simulado, digita, sai, abre de novo e despareia, decifrando o arquivo com a cifra da conta.

  No macOS, quem confere é a prova visual da CI (`scripts/macos/prova-visual.sh`): o arquivo cifrado depois de sair, o texto de volta no campo ao abrir de novo e o arquivo apagado pela recusa do token. Mudou a conversa, a lateral ou o formato do arquivo, roda o QA e a prova do macOS.
