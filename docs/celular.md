# Celular: regras da área

Para quem vai mexer em `apps/mobile`. As invariantes que valem para qualquer tarefa estão no [`AGENTS.md`](../AGENTS.md); aqui fica o que é só desta área e o texto completo das regras que lá aparecem resumidas.

Regras vizinhas: o aviso push está em [`aviso-push.md`](aviso-push.md); a busca dos pedidos pendentes, que o celular e o desktop seguem do mesmo jeito, em [`aprovacoes.md`](aprovacoes.md); o ícone, que tem um gerador para o celular, em [`desktop.md`](desktop.md). O que foi visto num aparelho, e o que não foi, está em [`limitacoes.md`](limitacoes.md).

## Sessão e servidor

- **401 só derruba a sessão que fez o pedido**: o app captura a sessão no início do pedido e só a apaga se ela ainda for a atual, e só quando o corpo do 401 traz o código `nao_autenticado` do servidor. Um 401 de proxy ou túnel e um erro de rede nunca deslogam.
- **Cliente do app testado contra o servidor**: `apps/server/src/contrato-app.test.ts` usa a lógica de `apps/mobile/src/lib` pela rede. Rota ou evento novo que o app consome ganha um caso ali.
- **Endereço do servidor no app**: `https://` sempre, menos `localhost` e endereços de rede privada, que aceitam `http://`. A regra existe em dois lugares, no celular (`endereco-servidor.ts`) e no desktop (`endereco.rs`), e os dois testam contra a mesma tabela, `packages/core/casos/endereco-servidor.json`. Mudar a regra é mudar a tabela e os dois lados.

## Campos e formulários

- **No celular, o contador conta como o contrato**: o campo com limite (`Campo`, com `limite`) mostra os caracteres pela conta do esquema (`contarCaracteres`, em `apps/mobile/src/lib/texto.ts`), não pelo `length` do JavaScript. O campo nativo conta unidades, então recebe um teto folgado (`tetoDoCampoNativo`), que nunca barra um texto que o contrato aceita; quem diz que passou do limite é o erro do formulário. O teste usa a mesma tabela do formulário, `packages/core/casos/bot-entrada.json`. Os formulários de bot e de pareamento só avisam depois de uma tentativa de enviar, e dali em diante o aviso de cada campo acompanha o que está nele: sai quando o campo volta a valer e volta se ele errar de novo (`avisosQueSeguem`, em `apps/mobile/src/lib/avisos.ts`, usada por `errosAposMudanca` e `errosDoPareamentoAposMudanca`). O campo de mensagem da conversa tem o mesmo teto, sem contador: a mensagem que passa do limite não sai, e a tela diz qual é o limite (`mensagem_longa_demais`, em `operacoes.ts`).
