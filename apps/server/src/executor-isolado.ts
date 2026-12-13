import { createServer, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { VARIAVEL_DA_CHAVE } from './acessos';
import { novoToken } from './ids';
import { Decisao, Inicio } from './isolamento';
import { linhas } from './motor-isolado';
import type { Motor } from './motor';
import { PRAZO_DO_PEDIDO_MS } from './gancho';

/** Dentro do contêiner, o gancho só fala com este intermediário em loopback.
 * A entrada padrão traz um pedido inicial e depois só decisões do servidor.
 * Não há banco, API do aparelho ou credencial do servidor neste processo. */
export async function executarIsolado(criar: (motor: string) => Motor, comando: string): Promise<never> {
  if (process.getuid?.() !== 10001 || process.pid !== 1) throw new Error('Executor fora do contêiner');
  process.stdout.write(JSON.stringify({ pronto: 1 }) + '\n');
  const entrada = linhas(process.stdin);
  const primeira = await entrada.next();
  if (primeira.done) throw new Error('Turno indisponível');
  const { chave, ...inicio } = Inicio.parse(JSON.parse(primeira.value));
  const variavel = VARIAVEL_DA_CHAVE[inicio.motor];
  if (chave && !variavel) throw new Error('Acesso incompatível');
  let numero = 0;
  const token = novoToken();
  const consultas = new Map<number, ServerResponse>();
  const gancho = createServer(async (req, res) => {
    const negar = () => res.writeHead(403).end();
    if (req.method !== 'POST' || req.url !== '/gancho' || req.headers['x-awika-turno'] !== token || consultas.size >= 16) {
      negar();
      return;
    }
    try {
      req.setEncoding('utf8');
      let corpo = '';
      for await (const parte of req) {
        corpo += parte;
        if (corpo.length > 1024 * 1024) return void negar();
      }
      const consulta = ++numero;
      consultas.set(consulta, res);
      const tempo = setTimeout(() => res.destroy(), PRAZO_DO_PEDIDO_MS);
      res.once('close', () => {
        clearTimeout(tempo);
        consultas.delete(consulta);
      });
      process.stdout.write(JSON.stringify({ consulta, corpo }) + '\n');
    } catch {
      res.destroy();
    }
  });
  await new Promise<void>((pronto, rejeitar) => {
    gancho.once('error', rejeitar);
    gancho.listen(0, '127.0.0.1', pronto);
  });
  const turno = criar(inicio.motor)({
    ...inicio,
    ...(chave && variavel && { ajusteDeAmbiente: { definir: { [variavel]: chave }, tirar: [] } }),
    gancho: { porta: (gancho.address() as AddressInfo).port, token, comando },
    aoTexto: (texto) => process.stdout.write(JSON.stringify({ texto }) + '\n'),
  });
  const decisoes = async () => {
    for await (const linha of entrada) {
      const { consulta, decisao, motivo } = Decisao.parse(JSON.parse(linha));
      const resposta = consultas.get(consulta);
      if (resposta) {
        consultas.delete(consulta);
        resposta.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ decisao, motivo }));
      }
    }
    // Perda do vínculo com o servidor. O processo é PID 1 e o contêiner termina junto.
    throw new Error('Servidor desconectado');
  };
  const fim = await Promise.race([turno.fim, decisoes()]);
  gancho.closeAllConnections();
  return new Promise<never>(() => {
    process.stdout.write(JSON.stringify({ fim }) + '\n', () => process.exit(0));
  });
}
