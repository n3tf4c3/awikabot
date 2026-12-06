// Um `claude` de mentira, para os testes do driver do Claude Code (`juiz.test.ts` e
// `motor-claude-code.test.ts`). Faz o turno de decisão, como o Claude Code 2.1.330 fez na prova da
// etapa 7: com `--json-schema`, a resposta sai pela ferramenta `StructuredOutput`, que passa antes
// pelo gancho; negada, o turno termina sem erro e sem `structured_output`. Não fala com modelo nenhum.
//
// CLAUDE_DE_MENTIRA_RESPOSTA  o JSON que vai em `structured_output` (padrão: uma resposta de afirmação)
// CLAUDE_DE_MENTIRA_ATRASO_MS espera antes de responder
// CLAUDE_DE_MENTIRA_RESULTADO campos a mais do evento `result`, em JSON: é por onde um teste põe o
//                             gasto do turno (`total_cost_usd`, `usage`)
// CLAUDE_DE_MENTIRA_EVENTOS   lista, em JSON, dos eventos da API que saem antes do `result`, cada um
//                             num `stream_event`, na ordem dada: é por onde um teste monta os blocos
//                             de um turno (`content_block_start`, `content_block_delta`, ...)
// CLAUDE_DE_MENTIRA_REGISTRO  arquivo onde grava as opções recebidas e a entrada padrão
// CLAUDE_DE_MENTIRA_TEIMOSO   ignora o pedido de parada: abre um processo que herda a saída dele,
//                             manda um trecho de texto e não sai mais. O registro leva os dois pids.
//
// O gancho é chamado como o gancho gerenciado da imagem chamaria: pela porta e pelo token que o
// driver põe no ambiente. Sem eles, nega, como o gancho de verdade.
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';

const escrever = (evento: Record<string, unknown>): void => {
  process.stdout.write(`${JSON.stringify(evento)}\n`);
};

async function passaPeloGancho(ferramenta: string, entrada: unknown): Promise<boolean> {
  const porta = process.env.AWIKA_PORTA_GANCHO;
  const token = process.env.AWIKA_TURNO_TOKEN;
  if (!porta || !token) return false;
  try {
    const resposta = await fetch(`http://127.0.0.1:${porta}/gancho`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-awika-turno': token },
      body: JSON.stringify({ hook_event_name: 'PreToolUse', tool_name: ferramenta, tool_input: entrada }),
    });
    return ((await resposta.json()) as { decisao?: unknown }).decisao === 'allow';
  } catch {
    return false;
  }
}

let entrada = '';
process.stdin.setEncoding('utf8');
for await (const parte of process.stdin) entrada += String(parte);
const argv = process.argv.slice(2);
if (process.env.CLAUDE_DE_MENTIRA_REGISTRO) writeFileSync(process.env.CLAUDE_DE_MENTIRA_REGISTRO, JSON.stringify({ argv, entrada }));

const sessao = 'sessao-de-mentira';
const aMais = JSON.parse(process.env.CLAUDE_DE_MENTIRA_RESULTADO ?? '{}') as Record<string, unknown>;
const comEsquema = argv.some((opcao) => opcao.startsWith('--json-schema='));
escrever({ type: 'system', subtype: 'init', session_id: sessao, tools: comEsquema ? ['StructuredOutput'] : ['Bash', 'Read'] });
await new Promise((ok) => setTimeout(ok, Number(process.env.CLAUDE_DE_MENTIRA_ATRASO_MS ?? 0)));

if (process.env.CLAUDE_DE_MENTIRA_TEIMOSO) {
  // Como um comando que o motor abriu e ficou rodando: herda a saída e a mantém aberta.
  const neto = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: ['ignore', 'inherit', 'inherit'] });
  process.on('SIGTERM', () => {});
  if (process.env.CLAUDE_DE_MENTIRA_REGISTRO) {
    writeFileSync(process.env.CLAUDE_DE_MENTIRA_REGISTRO, JSON.stringify({ argv, entrada, claude: process.pid, neto: neto.pid }));
  }
  escrever({ type: 'stream_event', session_id: sessao, event: { type: 'content_block_delta', delta: { type: 'text_delta', text: 'até aqui' } } });
  setInterval(() => {}, 1000);
} else if (!comEsquema) {
  for (const evento of JSON.parse(process.env.CLAUDE_DE_MENTIRA_EVENTOS ?? '[]') as unknown[]) {
    escrever({ type: 'stream_event', session_id: sessao, parent_tool_use_id: null, event: evento });
  }
  escrever({ type: 'result', subtype: 'success', is_error: false, result: 'sem esquema', session_id: sessao, ...aMais });
} else {
  const resposta: unknown = JSON.parse(process.env.CLAUDE_DE_MENTIRA_RESPOSTA ?? '{"resposta":false,"motivo":"2 + 2 = 4"}');
  const passou = await passaPeloGancho('StructuredOutput', resposta);
  escrever({ type: 'result', subtype: 'success', is_error: false, result: '', session_id: sessao, ...(passou ? { structured_output: resposta } : {}), ...aMais });
}
