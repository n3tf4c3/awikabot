import { spawn } from 'node:child_process';
import { configuracaoPorOpcao } from './configuracao-motor';
import { ajustarAmbiente, custoInformado, tokensInformados, usoConferido, type ComandoMcpGoogle, type Motor, type PedidoMotor, type ResultadoMotor, type UsoDoMotor } from './motor';
import { SERVIDOR_MCP_GOOGLE } from './politica';

/** Reduz a saída do motor a uma classe conhecida de falha, que é o que cabe num log. */
export function classificarFalha(saida: string): string {
  if (/no conversation found/i.test(saida)) return 'sessão do motor não encontrada';
  if (/usage limit|rate limit|overloaded|quota/i.test(saida)) return 'limite de uso do motor';
  if (/\blogin (expired|reached its time limit)\b/i.test(saida)) return 'motor sem login válido';
  if (/\/login\b|not logged in|authentication[_ ](?:error|failed|required)|unauthorized|invalid api key|invalid_grant|(?:oauth|token).{0,100}(?:expired|revoked|invalid)|(?:expired|revoked|invalid).{0,50}(?:oauth|token)/i.test(saida)) {
    return 'motor sem login válido';
  }
  return saida.trim() === '' ? 'sem saída de erro' : 'não classificado';
}

/**
 * A linha de comando e o ambiente de um turno. Toda opção vai na forma `--nome=valor`, e o texto
 * da pessoa vai pela entrada padrão: nenhum valor vindo do app é lido como opção.
 */
export function prepararChamada(
  pedido: Pick<PedidoMotor, 'instrucoes' | 'modelo' | 'esforco' | 'sessao' | 'gancho' | 'saida' | 'ajusteDeAmbiente' | 'mcpGoogle'>,
  opcoes: { ambiente: Record<string, string>; ganchoGerenciado: boolean; comandoMcpGoogle?: ComandoMcpGoogle },
): { args: string[]; ambiente: Record<string, string> } {
  const args = ['-p', '--output-format=stream-json', '--verbose', '--include-partial-messages', '--permission-mode=default'];
  // A pasta de trabalho é do bot: o que ele deixar em `.claude/` ou em `.mcp.json` não é lido como
  // configuração. Sem isto, um gancho gravado ali rodaria comandos no turno seguinte, sem aprovação.
  args.push('--setting-sources=user');
  if (pedido.saida) {
    // Turno de decisão: sem servidor MCP e com a resposta final presa ao esquema (`StructuredOutput`).
    // Sem `permitirLeitura` (o juiz), nenhuma ferramenta; com ela (bot revisor), só as de leitura,
    // que ainda passam pelo gancho e ficam presas à pasta do ambiente.
    const ferramentas = pedido.saida.permitirLeitura ? 'Read,Glob,Grep' : '';
    args.push(`--tools=${ferramentas}`, '--strict-mcp-config', `--json-schema=${JSON.stringify(pedido.saida.esquema)}`);
  } else if (pedido.mcpGoogle && pedido.gancho && opcoes.comandoMcpGoogle) {
    // Conector Google fechado: só o servidor `mcp-google` sobe, sem carregar outros MCPs da conta.
    // O token do turno vai somente pelo ambiente herdado, nunca na linha de comando nem em disco.
    const mcp = {
      mcpServers: {
        [SERVIDOR_MCP_GOOGLE]: {
          command: opcoes.comandoMcpGoogle.command,
          args: [...opcoes.comandoMcpGoogle.args],
        },
      },
    };
    args.push('--strict-mcp-config', `--mcp-config=${JSON.stringify(mcp)}`);
  }
  if (pedido.instrucoes) args.push(`--append-system-prompt=${pedido.instrucoes}`);
  if (pedido.modelo) args.push(`--model=${pedido.modelo}`);
  if (pedido.esforco) args.push(`--effort=${pedido.esforco}`);
  if (pedido.sessao) args.push(`--resume=${pedido.sessao}`);

  // Só o que `ambienteDoMotor` deixou passar, com o acesso escolhido para o motor (a chave de API
  // em `ANTHROPIC_API_KEY`, ou a variável tirada para valer a assinatura).
  const ambiente = ajustarAmbiente(opcoes.ambiente, pedido.ajusteDeAmbiente);
  if (pedido.gancho) {
    // O gancho roda antes de toda ferramenta. Quem decide é o servidor: leitura dentro da
    // pasta do bot passa, o resto espera a pessoa. O prazo cobre a espera inteira da aprovação.
    if (!opcoes.ganchoGerenciado) args.push(`--settings=${JSON.stringify(configuracaoPorOpcao(pedido.gancho.comando))}`);
    ambiente.AWIKA_PORTA_GANCHO = String(pedido.gancho.porta);
    ambiente.AWIKA_TURNO_TOKEN = pedido.gancho.token;
  }
  return { args, ambiente };
}

/**
 * O que o evento `result` do Claude Code diz do gasto do turno, ou `null` se não diz nada que se
 * aproveite. O custo vem em `total_cost_usd`. Os tokens vêm em `usage`: os de saída em
 * `output_tokens`, e os de entrada em três campos, que aqui viram um número só: `input_tokens`, os
 * gravados em cache (`cache_creation_input_tokens`) e os lidos dele (`cache_read_input_tokens`). Um
 * campo de cache ausente conta zero; um que veio e não é um inteiro não negativo deixa a entrada sem
 * número, porque a soma sem ele diria menos do que o turno mandou. Cada campo é lido sozinho: o que
 * falta num não tira o outro.
 */
export function usoDoResultado(evento: Record<string, unknown>): UsoDoMotor | null {
  const uso = typeof evento.usage === 'object' && evento.usage !== null ? (evento.usage as Record<string, unknown>) : {};
  let tokensEntrada = tokensInformados(uso.input_tokens);
  for (const emCache of [uso.cache_creation_input_tokens, uso.cache_read_input_tokens]) {
    if (emCache === undefined || emCache === null || tokensEntrada === null) continue;
    const lidos = tokensInformados(emCache);
    tokensEntrada = lidos === null ? null : tokensEntrada + lidos;
  }
  return usoConferido({ custoUsd: custoInformado(evento.total_cost_usd), tokensEntrada, tokensSaida: tokensInformados(uso.output_tokens) });
}

/**
 * O que falta ao texto que já chegou para que o bloco de texto seguinte comece depois de uma linha
 * em branco. O Claude Code manda os trechos de cada bloco sem nada entre um bloco e o outro: o que
 * o bot escreve antes de pedir uma ferramenta e o que escreve depois sairiam emendados. Antes do
 * primeiro texto não falta nada, e as quebras que o bloco anterior já trouxe no fim contam.
 */
export function separacaoDeBloco(textoAteAqui: string): string {
  if (textoAteAqui === '' || textoAteAqui.endsWith('\n\n')) return '';
  return textoAteAqui.endsWith('\n') ? '\n' : '\n\n';
}

/** Quanto o driver espera o Claude Code sair depois do pedido de parada, antes de matar o que ele abriu. */
export const PRAZO_DA_PARADA_MS = 5000;
/**
 * Depois de o processo sair numa parada, quanto se espera a saída dele fechar. Um comando que ele
 * abriu e que herdou a saída a manteria aberta, e o turno não fecharia.
 */
const PRAZO_DO_FECHAMENTO_MS = 1000;

/**
 * Dirige o binário do Claude Code sem modificação, em modo não interativo.
 * O login é o da pessoa dona do servidor, feito pelo próprio Claude Code; este código nunca o lê.
 */
export function criarMotorClaudeCode(opcoes: {
  binario: string;
  /** O que vem antes das opções: nos testes, um Claude Code de mentira rodado pelo Node. */
  prefixo?: string[];
  ambiente: Record<string, string>;
  /** Na imagem, o gancho já está na configuração gerenciada do motor e não vai na linha de comando. */
  ganchoGerenciado: boolean;
  /** Comando do servidor MCP stdio do conector Google, habilitado só em turnos de bot autorizados. */
  comandoMcpGoogle?: ComandoMcpGoogle;
  prazoDaParadaMs?: number;
}): Motor {
  return (pedido) => {
    const { args, ambiente } = prepararChamada(pedido, opcoes);
    const unix = process.platform !== 'win32';
    const filho = spawn(opcoes.binario, [...(opcoes.prefixo ?? []), ...args], {
      cwd: pedido.pasta,
      env: ambiente,
      stdio: ['pipe', 'pipe', 'pipe'],
      // Num grupo próprio, para que a parada alcance também os comandos que o Claude Code abriu.
      detached: unix,
    });

    let relogioDaParada: NodeJS.Timeout | undefined;
    let relogioDoFechamento: NodeJS.Timeout | undefined;
    /** Mata o processo e tudo o que ele abriu, pelo meio de cada sistema. */
    const matarArvore = (): void => {
      if (filho.pid === undefined) return;
      try {
        if (unix) process.kill(-filho.pid, 'SIGKILL');
        else spawn('taskkill', ['/pid', String(filho.pid), '/t', '/f'], { stdio: 'ignore', windowsHide: true }).on('error', () => filho.kill());
      } catch {
        // Já saiu.
      }
    };
    /** Numa parada, a saída que não fecha depois de o processo sair é fechada por aqui, e o turno termina. */
    const fecharSaidaNoPrazo = (): void => {
      if (relogioDoFechamento !== undefined) return;
      relogioDoFechamento = setTimeout(() => {
        filho.stdout.destroy();
        filho.stderr.destroy();
      }, PRAZO_DO_FECHAMENTO_MS);
      relogioDoFechamento.unref();
    };

    let texto = '';
    /** Um bloco de texto abriu (`content_block_start`) e ainda não trouxe trecho nenhum. */
    let blocoDeTextoAberto = false;
    let sessao = pedido.sessao;
    let parado = false;
    let resultadoComErro: boolean | null = null;
    let textoDoResultado: string | null = null;
    let estruturada: unknown;
    let uso: UsoDoMotor | null = null;
    let resto = '';
    let stderr = '';
    let errosDoResultado = '';

    const tratarLinha = (linha: string): void => {
      if (!linha.trim()) return;
      let evento: Record<string, unknown>;
      try {
        const lido: unknown = JSON.parse(linha);
        if (typeof lido !== 'object' || lido === null) return;
        evento = lido as Record<string, unknown>;
      } catch {
        return;
      }
      if (typeof evento.session_id === 'string') sessao = evento.session_id;
      if (evento.type === 'stream_event') {
        const daApi = evento.event as { type?: unknown; content_block?: { type?: unknown }; delta?: { type?: unknown; text?: unknown } } | undefined;
        if (daApi?.type === 'content_block_start' && daApi.content_block?.type === 'text') blocoDeTextoAberto = true;
        const delta = daApi?.delta;
        if (delta?.type === 'text_delta' && typeof delta.text === 'string' && delta.text !== '') {
          // A separação vai junto do primeiro trecho do bloco, e só se já havia texto: o bloco que
          // abre e não escreve nada não deixa linha em branco, e o que foi ao vivo é o que fica.
          const trecho = (blocoDeTextoAberto ? separacaoDeBloco(texto) : '') + delta.text;
          blocoDeTextoAberto = false;
          texto += trecho;
          pedido.aoTexto(trecho);
        }
      } else if (evento.type === 'result') {
        resultadoComErro = evento.is_error === true;
        if (Array.isArray(evento.errors)) errosDoResultado = evento.errors.filter((e) => typeof e === 'string').join('\n').slice(-2000);
        if (typeof evento.result === 'string') textoDoResultado = evento.result;
        // Com `--json-schema`, a resposta presa ao esquema vem aqui, fora do texto.
        if ('structured_output' in evento) estruturada = evento.structured_output;
        // O gasto é do turno, complete ele ou falhe: o motor fez a conta do que já tinha rodado.
        uso = usoDoResultado(evento);
      }
    };

    filho.stdout.setEncoding('utf8');
    filho.stdout.on('data', (parte: string) => {
      resto += parte;
      const linhas = resto.split('\n');
      resto = linhas.pop() ?? '';
      linhas.forEach(tratarLinha);
    });
    filho.stderr.setEncoding('utf8');
    filho.stderr.on('data', (parte: string) => {
      stderr = (stderr + parte).slice(-2000);
    });
    // O motor pode sair antes de ler a entrada; o erro de escrita não deve derrubar o servidor.
    filho.stdin.on('error', () => {});
    filho.stdin.end(pedido.texto);

    const fim = new Promise<ResultadoMotor>((ok) => {
      filho.on('error', (erro) => {
        console.error(`motor: não iniciou: ${erro.message}`);
        ok({ estado: 'falhou', texto, sessao: pedido.sessao });
      });
      filho.on('exit', () => {
        clearTimeout(relogioDaParada);
        if (!parado) return;
        // Numa parada, o que o Claude Code abriu e deixou para trás vai junto, mesmo que ele tenha saído sozinho.
        matarArvore();
        fecharSaidaNoPrazo();
      });
      filho.on('close', (codigo) => {
        clearTimeout(relogioDaParada);
        clearTimeout(relogioDoFechamento);
        tratarLinha(resto);
        if (parado) {
          ok({ estado: 'parada', texto, sessao, ...(uso ? { uso } : {}) });
          return;
        }
        const falhou = codigo !== 0 || resultadoComErro !== false;
        // A CLI também devolve diagnósticos em result. Nunca publique o erro bruto como resposta.
        if (falhou) {
          const motivo = classificarFalha([stderr, errosDoResultado, textoDoResultado].join('\n'));
          console.error(`motor: saiu com código ${codigo}; motivo: ${motivo}`);
          if (motivo === 'motor sem login válido') {
            const chave = Boolean(ambiente.ANTHROPIC_API_KEY);
            const aviso = chave
              ? 'O Claude Code recusou a chave de API. Confira a chave em Motores e tente novamente. Não envie a chave no chat.'
              : 'O login do Claude Code não é válido. Pode ter expirado ou sido revogado. No servidor, execute claude auth login no mesmo perfil da assinatura. Depois, tente novamente. Não envie códigos no chat.';
            const trecho = separacaoDeBloco(texto) + aviso;
            pedido.aoTexto(trecho);
            ok({ estado: 'falhou', falha: chave ? 'chave_claude' : 'login_claude', texto: texto + trecho,
              sessao: pedido.sessao, ...(uso ? { uso } : {}) });
            return;
          }
          if (!texto) {
            texto = motivo === 'limite de uso do motor'
              ? 'O Claude Code atingiu o limite de uso. Tente novamente mais tarde.'
              : 'O Claude Code não concluiu o pedido. Confira o motor no servidor.';
            pedido.aoTexto(texto);
          }
        } else if (!texto && textoDoResultado !== null) {
          texto = textoDoResultado;
          pedido.aoTexto(texto);
        }
        ok({ estado: falhou ? 'falhou' : 'completa', texto, sessao, ...(pedido.saida ? { estruturada } : {}), ...(uso ? { uso } : {}) });
      });
    });

    return {
      fim,
      parar: () => {
        if (parado) return;
        parado = true;
        // O processo pode já ter saído, com a saída presa por um comando que ele abriu.
        if (filho.exitCode !== null || filho.signalCode !== null) {
          matarArvore();
          fecharSaidaNoPrazo();
          return;
        }
        if (!unix) {
          // No Windows não há pedido de parada: o sinal já encerra o processo à força, e só ele.
          matarArvore();
          return;
        }
        // O Claude Code tem como fechar o turno sozinho. Quem não sai no prazo é morto, com o que abriu.
        filho.kill('SIGTERM');
        relogioDaParada = setTimeout(matarArvore, opcoes.prazoDaParadaMs ?? PRAZO_DA_PARADA_MS);
        relogioDaParada.unref();
      },
    };
  };
}
