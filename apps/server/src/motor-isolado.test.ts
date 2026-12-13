import { EventEmitter } from 'node:events';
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

function abrir() {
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
    gancho: null, instrucoes: '', texto: mensagem, modelo: null, esforco: null, sessao: null, aoTexto,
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
});
