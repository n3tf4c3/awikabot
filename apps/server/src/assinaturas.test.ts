import { expect, it, vi } from 'vitest';
import { MOTOR_PADRAO } from '@awikabot/core';
import type { Motor, PedidoMotor, ResultadoMotor } from './motor';
import { Assinaturas } from './assinaturas';
import { estadoDoClaude, type Consulta } from './manter-assinatura';

const pedido: PedidoMotor = {
  motor: MOTOR_PADRAO, texto: 'teste', instrucoes: '', modelo: null, esforco: null, pasta: '', gancho: null, sessao: null, aoTexto: () => {},
};
const sucesso: ResultadoMotor = { estado: 'completa', texto: 'ok', sessao: null };
const executar: Motor = () => ({ fim: Promise.resolve(sucesso), parar: () => {} });

it('status do Claude informa prazo sem confirmar uso nem devolver a resposta da conta', () => {
  const agora = Date.now();
  const perfil = { loggedIn: true, authMethod: 'claude.ai', email: 'privado' };
  const status = (dias: number) => estadoDoClaude({ ...perfil, loginExpiresAt: new Date(agora + dias * 86_400_000).toISOString() }, agora);
  expect(status(20)).toBe('ok');
  expect(status(4)).toBe('expirando');
  expect(status(-1)).toBe('vencido');
  expect(estadoDoClaude({ ...perfil, loginExpiresAt: null }, agora)).toBe('ok');
  expect(estadoDoClaude({ ...perfil, authMethod: 'api_key' }, agora)).toBe('indisponivel');
  expect(estadoDoClaude({ loggedIn: false }, agora)).toBe('recusado');
  expect(estadoDoClaude({}, agora)).toBe('indisponivel');
});

it('dois turnos esperam a mesma manutenção, cancelar um não inicia esse pedido nem interrompe o outro', async () => {
  const espera = Promise.withResolvers<Consulta>();
  const consultar = vi.fn(() => espera.promise);
  let versao = 'antes';
  const gestor = new Assinaturas(() => versao, consultar);
  const iniciar = vi.fn(executar);
  const motor = gestor.proteger(iniciar);
  const a = motor(pedido);
  const b = motor(pedido);
  expect(consultar).toHaveBeenCalledTimes(1);
  expect(gestor.estado(MOTOR_PADRAO)).toBe('verificando');
  expect(iniciar).not.toHaveBeenCalled();
  a.parar();
  expect((await a.fim).estado).toBe('parada');
  versao = 'renovado';
  espera.resolve('ok');
  expect(await b.fim).toEqual(sucesso);
  expect(iniciar).toHaveBeenCalledTimes(1);
  expect(gestor.estado(MOTOR_PADRAO)).toBe('usado');
  await motor(pedido).fim;
  expect(consultar).toHaveBeenCalledTimes(1);
  versao = 'substituido';
  expect(gestor.estado(MOTOR_PADRAO)).toBeUndefined();
  await motor(pedido).fim;
  expect(consultar).toHaveBeenCalledTimes(2);
});

it('uma recusa não repete a tarefa, não desaparece com status local positivo e não bloqueia outros motores', async () => {
  let tempo = 0;
  const consultar = vi.fn(async (): Promise<Consulta> => 'ok');
  const gestor = new Assinaturas(() => 'mesmo', consultar, () => tempo);
  const falhou = vi.fn<Motor>(() => ({ fim: Promise.resolve({ ...sucesso, estado: 'falhou', falha: 'login_claude' }), parar: () => {} }));
  await gestor.proteger(falhou)(pedido).fim;
  expect(falhou).toHaveBeenCalledTimes(1);
  expect(gestor.estado(MOTOR_PADRAO)).toBe('recusado');
  await gestor.proteger(executar)({ ...pedido, motor: 'codex' }).fim;
  expect(gestor.estado('codex')).toBe('usado');
  tempo += 600_000;
  const espera = Promise.withResolvers<ResultadoMotor>();
  const iniciado = Promise.withResolvers<void>();
  const b = gestor.proteger(() => { iniciado.resolve(); return { fim: espera.promise, parar: () => {} }; })(pedido);
  await iniciado.promise;
  expect(gestor.estado(MOTOR_PADRAO)).toBe('recusado');
  tempo += 600_000;
  await gestor.proteger(executar)(pedido).fim;
  expect(consultar).toHaveBeenCalledTimes(3);
  espera.resolve(sucesso);
  await b.fim;
  expect(gestor.estado(MOTOR_PADRAO)).toBe('usado');
});

it('não confunde erro de rede com login recusado, limita tentativas e conserva o alerta de prazo após sucesso', async () => {
  let tempo = 0;
  const consultar = vi.fn(async (): Promise<Consulta> => 'expirando').mockRejectedValueOnce(new Error('privado'));
  const gestor = new Assinaturas(() => 'mesmo', consultar, () => tempo);
  const motor = gestor.proteger(executar);
  const erro = await motor(pedido).fim;
  expect(erro.estado).toBe('falhou');
  expect(erro.texto).not.toContain('privado');
  expect(gestor.estado(MOTOR_PADRAO)).toBe('indisponivel');
  await motor(pedido).fim;
  expect(consultar).toHaveBeenCalledTimes(1);
  tempo += 600_000;
  expect(await motor(pedido).fim).toEqual(sucesso);
  expect(gestor.estado(MOTOR_PADRAO)).toBe('expirando');
});

it('sem perfil externo e com chave de API não inicia manutenção', async () => {
  const consultar = vi.fn(async (): Promise<Consulta> => 'ok');
  const gestor = new Assinaturas(m => m === 'codex' ? undefined : 'versao', consultar);
  const motor = gestor.proteger(executar);
  await motor({ ...pedido, motor: 'codex' }).fim;
  await motor({ ...pedido, acesso: 'chave' }).fim;
  await motor({ ...pedido, ajusteDeAmbiente: { definir: { ANTHROPIC_API_KEY: 'ficticia' }, tirar: [] } }).fim;
  expect(consultar).not.toHaveBeenCalled();
});

it('conta recusada na consulta não gasta turno e o perfil substituído libera uma nova consulta', async () => {
  let versao = 'inicial';
  const consultar = vi.fn(async (): Promise<Consulta> => 'ok').mockResolvedValueOnce('recusado');
  const gestor = new Assinaturas(() => versao, consultar);
  const iniciar = vi.fn(executar);
  const motor = gestor.proteger(iniciar);
  expect(await motor(pedido).fim).toMatchObject({ estado: 'falhou', falha: 'login_claude' });
  expect(iniciar).not.toHaveBeenCalled();
  expect(gestor.estado(MOTOR_PADRAO)).toBe('recusado');
  versao = 'nova';
  expect(await motor(pedido).fim).toEqual(sucesso);
  expect(consultar).toHaveBeenCalledTimes(2);
  expect(iniciar).toHaveBeenCalledTimes(1);
});

it.each(['codex', 'antigravity'])('registra a recusa de %s apenas na assinatura', async motor => {
  const gestor = new Assinaturas(() => 'v1', async () => 'ok');
  const protegido = gestor.proteger(() => ({
    fim: Promise.resolve({ estado: 'falhou', sessao: null, texto: '', loginRecusado: true }), parar: () => {},
  }));
  await protegido({ ...pedido, motor, acesso: 'chave' }).fim;
  expect(gestor.estado(motor)).toBeUndefined();
  await protegido({ ...pedido, motor }).fim;
  expect(gestor.estado(motor)).toBe('recusado');
});

it('um prazo atingido continua visível e a parada de um turno já iniciado chega ao executor', async () => {
  const gestor = new Assinaturas(() => 'v1', async () => 'vencido');
  const iniciado = Promise.withResolvers<void>();
  const espera = Promise.withResolvers<ResultadoMotor>();
  const parar = vi.fn(() => espera.resolve({ ...sucesso, estado: 'parada' }));
  const turno = gestor.proteger(() => {
    iniciado.resolve();
    return { fim: espera.promise, parar };
  })(pedido);
  await iniciado.promise;
  turno.parar();
  turno.parar();
  expect((await turno.fim).estado).toBe('parada');
  expect(parar).toHaveBeenCalledTimes(1);
  expect(gestor.estado(MOTOR_PADRAO)).toBe('vencido');
});
