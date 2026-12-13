import type { RespostaDoGancho } from './gancho';
import type { Gancho, Motor, ResultadoMotor, UsoDoMotor } from './motor';

/** Pergunta ao servidor pelo mesmo caminho que o gancho do motor real usa. */
async function consultarGancho(gancho: Gancho, ferramenta: string, entrada: Record<string, unknown>): Promise<RespostaDoGancho> {
  try {
    const resposta = await fetch(`http://127.0.0.1:${gancho.porta}/gancho`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-awika-turno': gancho.token },
      body: JSON.stringify({ hook_event_name: 'PreToolUse', tool_name: ferramenta, tool_input: entrada }),
    });
    return (await resposta.json()) as RespostaDoGancho;
  } catch {
    return { decisao: 'deny', motivo: 'servidor de aprovação fora do ar' };
  }
}

/**
 * O gasto que todo turno do motor simulado informa ao terminar completo, o de decisão também: é o
 * que deixa um teste ver a conta de uma tarefa andar de uma tentativa para a outra. O turno parado
 * não informa nada, como o de um motor que foi morto antes de fazer a conta. O custo é uma fração
 * exata em binário: a soma de vários turnos não ganha erro de arredondamento.
 */
export const USO_SIMULADO: UsoDoMotor = { custoUsd: 0.015625, tokensEntrada: 12, tokensSaida: 8 };

/** A marca com que um teste escolhe a resposta do turno de decisão: `!juiz <valor>`, em qualquer ponto do texto. */
const MARCA_DO_JUIZ = /!juiz ([a-z0-9_-]+)/;

/** O valor da marca que não cabe em esquema nenhum: é como um teste pede uma resposta fora do esquema. */
const RESPOSTA_INVALIDA = 'invalida';

/** O valor da marca que faz o turno de decisão não responder: ele só termina se for parado. */
const RESPOSTA_QUE_NAO_VEM = 'demora';

/**
 * A marca com que um teste faz o turno de decisão pedir uma ferramenta pelo gancho antes de
 * responder: `!revisor-ler <caminho>` pede `Read` e `!revisor-gravar <caminho>` pede `Write`.
 * O veredito do gancho vai no `motivo` da resposta, para o teste conferir o que passou e o que negou.
 */
const FERRAMENTA_DO_REVISOR = /!revisor-(ler|gravar) ([^\r\n]+)/;

/**
 * O texto que faz o bot falar e não terminar: `!demora <fala>`, no começo do texto do turno ou de uma
 * linha dele. Numa tarefa, o texto do turno é o título e, depois de uma linha em branco, a descrição:
 * é na descrição que o teste escreve a marca. O turno só termina se for parado.
 */
const FALA_QUE_NAO_TERMINA = /(?:^|\n)!demora (.+)$/s;

/**
 * A resposta do turno de decisão. Sem marca no texto, a primeira que o esquema admite: a primeira
 * opção, o primeiro membro da equipe, a menor nota, ou `false`. Com a marca, o valor dela, se o esquema o admite; `invalida` sai
 * como está, fora do esquema; outro valor que o esquema não admite não muda nada.
 */
function respostaSimulada(esquema: Record<string, unknown>, texto: string): unknown {
  type Valor = { type?: unknown; enum?: unknown[]; items?: { enum?: unknown[] }; minimum?: unknown; maximum?: unknown };
  const valor = (esquema.properties as { resposta?: Valor } | undefined)?.resposta;
  const marca = MARCA_DO_JUIZ.exec(texto)?.[1];
  if (Array.isArray(valor?.enum)) {
    if (marca !== undefined && valor.enum.includes(marca)) return marca;
    return marca === RESPOSTA_INVALIDA ? RESPOSTA_INVALIDA : valor.enum[0];
  }
  if (marca === RESPOSTA_INVALIDA) return RESPOSTA_INVALIDA;
  if (valor?.type === 'array' && Array.isArray(valor.items?.enum)) return valor.items.enum.slice(0, 1);
  if (valor?.type === 'integer') {
    const nota = Number(marca);
    const cabe = marca !== undefined && Number.isInteger(nota) && nota >= Number(valor.minimum) && nota <= Number(valor.maximum);
    return cabe ? nota : valor.minimum;
  }
  return marca === 'true';
}

/**
 * Motor de teste: devolve o texto recebido, palavra por palavra. Não fala com modelo nenhum.
 * Três textos fazem o papel de um pedido de ferramenta, sem executar nada: `!comando <linha>`
 * pede para rodar um comando, `!ler <caminho>` pede para ler um arquivo e `!gravar <caminho>`
 * pede para gravar um. `!demora <fala>`, no começo do texto ou de uma linha dele, diz a fala e não
 * termina: o turno fica no ar até alguém o parar, como um bot no meio de uma resposta, e assim um
 * teste não depende de quanto a resposta dura. Num turno de decisão, responde a primeira coisa que o esquema admite, a não
 * ser que o texto do turno traga a marca `!juiz <valor>`: aí responde esse valor, se o esquema o
 * admite, `!juiz invalida` faz a resposta sair fora do esquema, e `!juiz demora` deixa o turno sem
 * resposta até alguém o parar, como um juiz que não termina. A marca vale em qualquer ponto do
 * texto, e a primeira é a que conta: na revisão de uma tarefa, o texto do juiz leva a descrição
 * dela, então é na descrição que o teste a escreve. Todo turno que termina completo informa o mesmo
 * gasto, `USO_SIMULADO`.
 */
export function criarMotorSimulado(opcoes: { atrasoMs?: number } = {}): Motor {
  const atrasoMs = opcoes.atrasoMs ?? 15;

  return (pedido) => {
    let texto = '';
    let terminado = false;
    let relogio: NodeJS.Timeout | undefined;
    let resolver: (resultado: ResultadoMotor) => void = () => {};
    const fim = new Promise<ResultadoMotor>((ok) => {
      resolver = ok;
    });

    const terminar = (estado: ResultadoMotor['estado']): void => {
      if (terminado) return;
      terminado = true;
      clearTimeout(relogio);
      resolver({ estado, texto, sessao: pedido.sessao ?? 'sessao-simulada', ...(estado === 'completa' ? { uso: { ...USO_SIMULADO } } : {}) });
    };

    const falar = (fala: string, termina = true): void => {
      const partes = fala.match(/\S+\s*/g) ?? [];
      const passo = (indice: number): void => {
        if (terminado) return;
        const parte = partes[indice];
        if (parte === undefined) {
          // Sem terminar, o turno fica no ar até o `parar`, que o fecha como parado, com o que foi dito.
          if (termina) terminar('completa');
          return;
        }
        texto += parte;
        pedido.aoTexto(parte);
        relogio = setTimeout(() => passo(indice + 1), atrasoMs);
      };
      relogio = setTimeout(() => passo(0), atrasoMs);
    };

    const ferramenta = /^!(comando|ler|gravar) (.+)$/s.exec(pedido.texto);
    const semFim = FALA_QUE_NAO_TERMINA.exec(pedido.texto);
    if (pedido.saida && MARCA_DO_JUIZ.exec(pedido.texto)?.[1] === RESPOSTA_QUE_NAO_VEM) {
      // Não responde: o turno fica no ar até o `parar`, que o fecha como parado.
    } else if (pedido.saida) {
      // Turno de decisão: como o Claude Code, entrega a resposta pela `StructuredOutput`, que passa
      // pelo gancho. Sem a passagem, o turno termina sem resposta.
      const saida = pedido.saida;
      const ferramentaDoRevisor = FERRAMENTA_DO_REVISOR.exec(pedido.texto);
      const decidir = async (): Promise<void> => {
        let motivo = 'resposta do motor simulado';
        if (ferramentaDoRevisor) {
          const [, tipo = '', alvo = ''] = ferramentaDoRevisor;
          const vereditoDaFerramenta: RespostaDoGancho =
            pedido.gancho === null
              ? { decisao: 'deny', motivo: 'sem gancho' }
              : tipo === 'ler'
                ? await consultarGancho(pedido.gancho, 'Read', { file_path: alvo })
                : await consultarGancho(pedido.gancho, 'Write', { file_path: alvo, content: 'conteúdo de teste' });
          motivo =
            vereditoDaFerramenta.decisao === 'allow'
              ? `ferramenta permitida: ${alvo}`
              : `ferramenta negada: ${vereditoDaFerramenta.motivo}`;
        }
        if (terminado) return;
        const resposta = { resposta: respostaSimulada(saida.esquema, pedido.texto), motivo };
        const veredito: RespostaDoGancho =
          pedido.gancho === null
            ? { decisao: 'deny', motivo: 'sem gancho' }
            : await consultarGancho(pedido.gancho, 'StructuredOutput', resposta);
        if (terminado) return;
        terminado = true;
        resolver({
          estado: 'completa',
          texto: '',
          sessao: 'sessao-simulada',
          ...(veredito.decisao === 'allow' ? { estruturada: resposta } : {}),
          uso: { ...USO_SIMULADO },
        });
      };
      void decidir();
    } else if (ferramenta) {
      const [, tipo = '', alvo = ''] = ferramenta;
      const consulta =
        pedido.gancho === null
          ? Promise.resolve<RespostaDoGancho>({ decisao: 'deny', motivo: 'sem gancho' })
          : tipo === 'comando'
            ? consultarGancho(pedido.gancho, 'Bash', { command: alvo })
            : tipo === 'gravar'
              ? consultarGancho(pedido.gancho, 'Write', { file_path: alvo, content: 'conteúdo de teste' })
              : consultarGancho(pedido.gancho, 'Read', { file_path: alvo });
      const rotulos: Record<string, [string, string]> = {
        comando: ['Comando permitido', 'Comando negado'],
        ler: ['Leitura permitida', 'Leitura negada'],
        gravar: ['Gravação permitida', 'Gravação negada'],
      };
      const [permitido, negado] = rotulos[tipo] ?? ['Permitido', 'Negado'];
      void consulta.then((resposta) => {
        falar(resposta.decisao === 'allow' ? `${permitido}: ${alvo}` : `${negado}: ${resposta.motivo}`);
      });
    } else if (semFim) {
      falar(semFim[1] ?? '', false);
    } else {
      falar(`Você disse: ${pedido.texto}`);
    }

    return { fim, parar: () => terminar('parada') };
  };
}
