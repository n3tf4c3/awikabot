import { createServer, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Readable, Writable } from 'node:stream';
import { VARIAVEL_DA_CHAVE } from './acessos';
import { novoToken } from './ids';
import { Decisao, Inicio } from './isolamento';
import { linhas } from './motor-isolado';
import type { Motor } from './motor';
import { PRAZO_DO_PEDIDO_MS, TAMANHO_MAXIMO_PEDIDO_GOOGLE } from './gancho';

const LIMITE_CONCORRENTES = 16;
const LIMITE_GANCHO = 1024 * 1024;

export interface CanalDoExecutor {
  stdin: Readable;
  stdout: Writable;
  criar: (motor: string) => Motor;
  comando: string;
}

/**
 * Núcleo do executor isolado sobre um canal `stdin`/`stdout`. O servidor HTTP em loopback dentro
 * do contêiner aceita apenas `POST /gancho` e `POST /google/executar` autenticados pelo token
 * efêmero local e encaminha cada pedido em quadros tipados ao processo do servidor no host.
 */
export async function executarNoCanal({ stdin, stdout, criar, comando }: CanalDoExecutor): Promise<void> {
  stdout.write(JSON.stringify({ pronto: 1 }) + '\n');
  const entrada = linhas(stdin);
  const primeira = await entrada.next();
  if (primeira.done) throw new Error('Turno indisponível');
  const { chave, ...inicio } = Inicio.parse(JSON.parse(primeira.value));
  const variavel = VARIAVEL_DA_CHAVE[inicio.motor];
  if (chave && !variavel) throw new Error('Acesso incompatível');
  let numero = 0;
  const token = novoToken();
  const consultas = new Map<number, ServerResponse>();
  const consultasGoogle = new Map<number, ServerResponse>();
  const gancho = createServer(async (req, res) => {
    const negar = () => res.writeHead(403).end();
    const rota = req.url === '/gancho' ? 'gancho' : req.url === '/google/executar' ? 'google' : null;
    if (
      req.method !== 'POST' ||
      rota === null ||
      req.headers['x-awika-turno'] !== token ||
      consultas.size + consultasGoogle.size >= LIMITE_CONCORRENTES
    ) {
      negar();
      return;
    }
    const limite = rota === 'google' ? TAMANHO_MAXIMO_PEDIDO_GOOGLE : LIMITE_GANCHO;
    try {
      const partes: Buffer[] = [];
      let bytes = 0;
      for await (const parte of req) {
        const bloco = Buffer.isBuffer(parte) ? parte : Buffer.from(parte as string, 'utf8');
        bytes += bloco.length;
        if (bytes > limite) {
          res.writeHead(rota === 'google' ? 413 : 403, rota === 'google' ? { 'content-type': 'application/json' } : undefined)
            .end(rota === 'google' ? JSON.stringify({ ok: false, erro: 'pedido_grande_demais' }) : undefined);
          return;
        }
        partes.push(bloco);
      }
      const corpo = Buffer.concat(partes).toString('utf8');
      const consulta = ++numero;
      const mapa = rota === 'google' ? consultasGoogle : consultas;
      mapa.set(consulta, res);
      const tempo = setTimeout(() => res.destroy(), PRAZO_DO_PEDIDO_MS);
      res.once('close', () => {
        clearTimeout(tempo);
        mapa.delete(consulta);
      });
      stdout.write(JSON.stringify(rota === 'google' ? { google: consulta, corpo } : { consulta, corpo }) + '\n');
    } catch {
      res.destroy();
    }
  });
  await new Promise<void>((pronto, rejeitar) => {
    gancho.once('error', rejeitar);
    gancho.listen(0, '127.0.0.1', pronto);
  });
  try {
    const turno = criar(inicio.motor)({
      ...inicio,
      ...(chave && variavel && { ajusteDeAmbiente: { definir: { [variavel]: chave }, tirar: [] } }),
      gancho: { porta: (gancho.address() as AddressInfo).port, token, comando },
      aoTexto: (texto) => stdout.write(JSON.stringify({ texto }) + '\n'),
    });
    const decisoes = async () => {
      for await (const linha of entrada) {
        const mensagem = Decisao.parse(JSON.parse(linha));
        if ('consulta' in mensagem) {
          const resposta = consultas.get(mensagem.consulta);
          if (resposta) {
            consultas.delete(mensagem.consulta);
            resposta.writeHead(200, { 'content-type': 'application/json' })
              .end(JSON.stringify({ decisao: mensagem.decisao, motivo: mensagem.motivo }));
          }
        } else {
          const resposta = consultasGoogle.get(mensagem.google);
          if (resposta) {
            consultasGoogle.delete(mensagem.google);
            resposta.writeHead(mensagem.status, { 'content-type': 'application/json' })
              .end(JSON.stringify(mensagem.resposta));
          }
        }
      }
      // Perda do vínculo com o servidor. O processo é PID 1 e o contêiner termina junto.
      throw new Error('Servidor desconectado');
    };
    const fim = await Promise.race([turno.fim, decisoes()]);
    await new Promise<void>((pronto) => {
      stdout.write(JSON.stringify({ fim }) + '\n', () => pronto());
    });
  } finally {
    gancho.closeAllConnections();
    await new Promise<void>((pronto) => gancho.close(() => pronto()));
  }
}

/** Dentro do contêiner, o gancho e o cliente Google só falam com este intermediário em loopback.
 * A entrada padrão traz um pedido inicial e depois só decisões/respostas do servidor.
 * Não há banco, API do aparelho, token OAuth ou credencial do servidor neste processo. */
export async function executarIsolado(criar: (motor: string) => Motor, comando: string): Promise<never> {
  if (process.getuid?.() !== 10001 || process.pid !== 1) throw new Error('Executor fora do contêiner');
  await executarNoCanal({ stdin: process.stdin, stdout: process.stdout, criar, comando });
  return new Promise<never>(() => {
    process.exit(0);
  });
}
