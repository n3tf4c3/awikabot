import { spawn, spawnSync } from 'node:child_process';
import type { Readable } from 'node:stream';
import { chamarGoogleNoServidor, executarGancho } from './gancho';
import { criarPlano, lerEvento, type Isolamento } from './isolamento';
import type { Motor, PedidoMotor, ResultadoMotor } from './motor';

const FALHA = 'Não foi possível concluir o turno isolado. Confira o Podman, a imagem, a pasta e o acesso do motor no servidor.';
const PODMAN = '/usr/bin/podman';
const LIMITE = 8 * 1024 * 1024;

/** Limite por quadro, inclusive se o outro processo não terminar a linha. */
export async function* linhas(fluxo: Readable) {
  fluxo.setEncoding('utf8');
  let resto = '';
  for await (const trecho of fluxo) {
    const partes = (resto + trecho).split('\n');
    resto = partes.pop()!;
    if (resto.length > LIMITE) throw new Error('Quadro incompleto');
    for (const linha of partes) {
      if (linha.length > LIMITE) throw new Error('Quadro grande');
      yield linha;
    }
  }
  if (resto) throw new Error('Quadro truncado');
}

async function perguntar(pedido: PedidoMotor, corpo: string) {
  let resposta = '';
  await executarGancho(pedido.gancho, {
    lerEntrada: () => corpo,
    escrever: (texto) => { resposta = texto; },
  });
  const saida = JSON.parse(resposta).hookSpecificOutput;
  return {
    decisao: saida.permissionDecision === 'allow' ? 'allow' : 'deny',
    motivo: String(saida.permissionDecisionReason),
  };
}

function falha(pedido: PedidoMotor): ResultadoMotor {
  pedido.aoTexto(FALHA);
  return { estado: 'falhou', texto: FALHA, sessao: null };
}

/** Executa apenas o Podman local. O servidor conserva o gancho real e toma a decisão.
 * A imagem recebe um pedido por stdin e devolve eventos pelo stdout, nunca argumentos de shell. */
export function criarMotorIsolado(opcoes: Isolamento, ambiente: Record<string, string>): Motor {
  const execucao = { env: ambiente, cwd: '/', windowsHide: true };
  const prova = spawnSync(PODMAN, ['--remote=false', 'info', '--format={{.Host.Security.Rootless}}'], {
    ...execucao, encoding: 'utf8', timeout: 15_000,
  });
  if (prova.status !== 0 || prova.stdout?.trim() !== 'true') throw new Error('O Podman local sem privilégios é obrigatório.');
  const imagem = spawnSync(PODMAN, ['--remote=false', 'image', 'exists', opcoes.imagem], { ...execucao, timeout: 15_000 });
  if (imagem.status !== 0) throw new Error('A imagem local dos motores não foi encontrada.');
  return (pedido) => {
    let plano: ReturnType<typeof criarPlano>;
    try {
      plano = criarPlano(opcoes, pedido);
    } catch {
      return { fim: Promise.resolve(falha(pedido)), parar: () => {} };
    }
    const { nome, args, inicio } = plano;
    const processo = spawn(PODMAN, args, { ...execucao, stdio: ['pipe', 'pipe', 'ignore'] });
    const terminou = new Promise<boolean>((resolve) => {
      processo.on('error', () => resolve(false));
      processo.on('close', (codigo) => resolve(codigo === 0));
    });
    let parado = false;
    let limpeza: Promise<boolean> | undefined;
    // Nunca encerrar o grupo do servidor. Apenas o contêiner deste turno, com
    // nome aleatório gerado aqui. --rm e o prazo do runtime cobrem queda do cliente.
    const remover = () => limpeza ??= new Promise<boolean>((resolve) => {
      processo.stdin.destroy();
      const remocao = spawn(PODMAN, ['--remote=false', 'rm', '--force', '--ignore', nome], { ...execucao, timeout: 15_000, stdio: 'ignore' });
      remocao.on('error', () => resolve(false));
      remocao.on('close', (codigo) => resolve(codigo === 0));
    });
    const parar = () => {
      if (parado) return;
      parado = true;
      void remover();
    };
    processo.stdin.on('error', () => {});
    const fim = (async (): Promise<ResultadoMotor> => {
      let resultado: ResultadoMotor | undefined;
      let iniciou = false;
      let parcial = '';
      const partida = setTimeout(() => { void remover(); }, 30_000);
      try {
        for await (const linha of linhas(processo.stdout)) {
          if (parado || limpeza) break;
          const evento = lerEvento(linha);
          if (!iniciou) {
            if (!('pronto' in evento)) throw new Error('Executor incompatível');
            clearTimeout(partida);
            iniciou = true;
            // Até aqui é possível cancelar sem que uma CLI veja o pedido ou sua credencial.
            processo.stdin.write(JSON.stringify(inicio) + '\n');
            continue;
          }
          if ('pronto' in evento) throw new Error('Executor reiniciado');
          if (resultado) throw new Error('Evento após o encerramento');
          if ('texto' in evento) {
            parcial += evento.texto;
            pedido.aoTexto(evento.texto);
          }
          else if ('fim' in evento) resultado = evento.fim;
          else if ('google' in evento) {
            const { google, corpo } = evento;
            // Uma escrita no Google pode esperar aprovação humana. A parada e o fim do turno não esperam o cartão.
            void chamarGoogleNoServidor(pedido.gancho, corpo).then((retorno) => {
              if (!parado && !resultado && !processo.stdin.destroyed) {
                processo.stdin.write(JSON.stringify({ google, status: retorno.status, resposta: retorno.resposta }) + '\n');
              }
            }).catch(() => { void remover(); });
          }
          else {
            const { consulta, corpo } = evento;
            // Uma aprovação pode demorar. A parada e o fim do turno não esperam o cartão.
            void perguntar(pedido, corpo).then((resposta) => {
              if (!parado && !resultado && !processo.stdin.destroyed) processo.stdin.write(JSON.stringify({ consulta, ...resposta }) + '\n');
            }).catch(() => { void remover(); });
          }
        }
        if (await terminou && resultado && !parado && !limpeza) return resultado;
      } catch {
        // Nunca devolver saída de erro, parâmetros, texto de outro quadro ou dados da CLI.
      } finally {
        clearTimeout(partida);
      }
      const removido = await remover();
      if (parado && removido) return { estado: 'parada', texto: parcial, sessao: pedido.sessao };
      return { ...falha(pedido), texto: parcial + FALHA };
    })();
    return { fim, parar };
  };
}
