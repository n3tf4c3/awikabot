import { EventEmitter } from 'node:events';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { PassThrough } from 'node:stream';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import path from 'node:path';
import { tmpdir } from 'node:os';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MOTOR_PADRAO } from '@awikabot/core';
import type { PedidoMotor } from './motor';
import { criarMotorIsolado } from './motor-isolado';

const podman = vi.hoisted(() => ({ spawnSync: vi.fn(), spawn: vi.fn() }));
vi.mock('node:child_process', () => podman);

const botId = 'abcdefgh12345678';
const imagem = 'sha256:' + 'b'.repeat(64);
const mensagem = 'pedido que deve esperar a confirmação';
let dados: string;
beforeEach(() => {
  dados = mkdtempSync(path.join(tmpdir(), 'motor-isolado-'));
  mkdirSync(path.join(dados, 'trabalho', botId), { recursive: true });
  podman.spawnSync.mockReturnValue({ status: 0, stdout: 'true' });
});
afterEach(() => {
  vi.resetAllMocks();
  rmSync(dados, { recursive: true, force: true });
});

function abrir(gancho: PedidoMotor['gancho'] = null) {
  const filho = Object.assign(new EventEmitter(), { stdin: new PassThrough(), stdout: new PassThrough() });
  let entrada = '';
  filho.stdin.on('data', (parte) => { entrada += parte; });
  const encerrar = (codigo: number) => {
    filho.stdout.end();
    filho.emit('close', codigo);
  };
  podman.spawn.mockReturnValueOnce(filho).mockImplementation(() => {
    const remocao = new EventEmitter();
    queueMicrotask(() => {
      encerrar(1);
      remocao.emit('close', 0);
    });
    return remocao;
  });
  const motor = criarMotorIsolado({ dados, imagem, rede: 'nenhuma' }, {});
  const aoTexto = vi.fn();
  const pedido: PedidoMotor = {
    escopo: { botId, tarefaId: null }, pasta: path.join(dados, 'trabalho', botId), motor: MOTOR_PADRAO,
    gancho, instrucoes: '', texto: mensagem, modelo: null, esforco: null, sessao: null, aoTexto,
    ajusteDeAmbiente: { definir: { ANTHROPIC_API_KEY: 'teste-efemero' }, tirar: [] },
  };
  const emitir = (evento: unknown) => filho.stdout.write(JSON.stringify(evento) + '\n');
  const turno = motor(pedido);
  return { turno, aoTexto, entrada: () => entrada, emitir, encerrar };
}

describe('protocolo privado de execução', () => {
  it('recusa runtime privilegiado ou imagem ausente antes de iniciar turnos', () => {
    const criar = () => criarMotorIsolado({ dados, imagem, rede: 'nenhuma' }, {});
    podman.spawnSync.mockReturnValueOnce({ status: 0, stdout: 'false' });
    expect(criar).toThrow();
    podman.spawnSync.mockReturnValueOnce({ status: 0, stdout: 'true' }).mockReturnValueOnce({ status: 1 });
    expect(criar).toThrow();
    expect(podman.spawn).not.toHaveBeenCalled();
  });

  it('uma parada imediata cancela apenas a instância criada e não envia o pedido', async () => {
    const { turno, entrada } = abrir();
    turno.parar();
    turno.parar();
    expect(await turno.fim).toMatchObject({ estado: 'parada' });
    expect(entrada()).toBe('');
    expect(podman.spawn).toHaveBeenCalledTimes(2);
    const nome = podman.spawn.mock.calls[0]![1].find((s: string) => s.startsWith('--name=')).slice(7);
    expect(nome).toMatch(/^awika-turno-/);
    expect(podman.spawn.mock.calls[1]![1]).toEqual(['--remote=false', 'rm', '--force', '--ignore', nome]);
  });

  it('transmite o pedido apenas ao executor pronto, nega sem gancho e exige o fim do processo', async () => {
    const { emitir, entrada, aoTexto, turno, encerrar } = abrir();
    expect(entrada()).toBe('');
    emitir({ pronto: 1 });
    emitir({ consulta: 1, corpo: '{}' });
    await expect.poll(entrada).toContain('"decisao":"deny"');
    expect(entrada()).toContain(mensagem);
    const fim = { texto: 'resposta', sessao: 'abc', estado: 'completa' };
    emitir({ texto: 'resposta' });
    emitir({ fim });
    encerrar(0);
    expect(await turno.fim).toEqual(fim);
    expect(aoTexto).toHaveBeenCalledWith('resposta');
    expect(podman.spawn).toHaveBeenCalledOnce();
  });

  it.each(['antes', 'depois', 'erro'])('recusa uma sequência inválida (%s) sem devolver o quadro ao app', async (tipo) => {
    const { emitir, entrada, turno, encerrar } = abrir();
    if (tipo !== 'antes') emitir({ pronto: 1 });
    emitir({ fim: { texto: 'descartar', sessao: 'descartar', estado: 'completa' } });
    if (tipo === 'depois') emitir({ texto: 'descartar' });
    encerrar(tipo === 'erro' ? 1 : 0);
    const resultado = await turno.fim;
    if (tipo === 'antes') expect(entrada()).toBe('');
    expect(resultado).toMatchObject({ estado: 'falhou', sessao: null });
    expect(resultado.texto).not.toMatch(/teste-efemero|descartar/);
  });

  it('repassa quadros Google ao gancho real no host com o token do servidor e falha fechado sem gancho', async () => {
    const semGancho = abrir(null);
    semGancho.emitir({ pronto: 1 });
    semGancho.emitir({ google: 1, corpo: '{"servico":"calendar"}' });
    await expect.poll(semGancho.entrada).toContain('"google":1');
    expect(semGancho.entrada()).toContain('"erro":"gancho_sem_configuracao"');
    semGancho.emitir({ fim: { texto: 'ok', sessao: null, estado: 'completa' } });
    semGancho.encerrar(0);
    await semGancho.turno.fim;

    let tokenRecebido = '';
    let rotaRecebida = '';
    const servidor: Server = createServer((req, res) => {
      tokenRecebido = String(req.headers['x-awika-turno'] ?? '');
      rotaRecebida = String(req.url ?? '');
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ ok: true, resumo: 'Eventos lidos com seguranca' }));
    });
    await new Promise<void>((pronto) => servidor.listen(0, '127.0.0.1', () => pronto()));
    try {
      const porta = (servidor.address() as AddressInfo).port;
      const comGancho = abrir({ comando: 'gancho', porta, token: 'token-real-servidor' });
      comGancho.emitir({ pronto: 1 });
      comGancho.emitir({ google: 7, corpo: '{"servico":"calendar","modo":"leitura","operacao":"listar_eventos","destino":"primary"}' });
      await expect.poll(comGancho.entrada).toContain('"google":7');
      expect(rotaRecebida).toBe('/google/executar');
      expect(tokenRecebido).toBe('token-real-servidor');
      expect(comGancho.entrada()).toContain('"resumo":"Eventos lidos com seguranca"');
      // O token real do servidor nunca vai para o stdin do contêiner.
      expect(comGancho.entrada()).not.toContain('token-real-servidor');
      comGancho.emitir({ fim: { texto: 'pronto', sessao: null, estado: 'completa' } });
      comGancho.encerrar(0);
      expect(await comGancho.turno.fim).toEqual({ texto: 'pronto', sessao: null, estado: 'completa' });
    } finally {
      servidor.closeAllConnections();
      await new Promise<void>((fim) => servidor.close(() => fim()));
    }
  });
});
