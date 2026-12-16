// O gestor de turnos por dentro: o que vai para o banco enquanto a resposta chega, o que ele
// recusa quando o servidor está saindo, e o que sobra quando o começo de um turno falha.
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { afterAll, describe, expect, it } from 'vitest';
import { GestorDeAprovacoes } from './aprovacoes';
import { abrirBanco, type Banco } from './banco';
import { criarAmbiente } from './ambientes';
import { criarBot, obterBot } from './bots';
import { listarMensagens, listarMensagensDaTarefa } from './conversa';
import { Barramento } from './eventos';
import { Ganchos } from './gancho';
import { GestorIntegracaoGoogle } from './google';
import { despacharPorMotor, type Motor, type PedidoMotor, type ResultadoMotor } from './motor';
import { gravarPerfil } from './profissoes';
import { criarMotorSimulado } from './motor-simulado';
import { criarTarefa, moverTarefa, obterTarefa } from './tarefas';
import { GestorDeTurnos } from './turnos';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-turnos-'));
const bancos: Banco[] = [];
afterAll(() => {
  for (const banco of bancos) if (banco.isOpen) banco.close();
  rmSync(pasta, { recursive: true, force: true });
});

function novoBanco(): Banco {
  const banco = abrirBanco(':memory:');
  bancos.push(banco);
  return banco;
}

const esperar = async (condicao: () => boolean, limiteMs = 3000): Promise<void> => {
  const fim = Date.now() + limiteMs;
  while (!condicao() && Date.now() < fim) await new Promise((ok) => setTimeout(ok, 5));
  expect(condicao()).toBe(true);
};
const pausa = (ms: number): Promise<void> => new Promise((ok) => setTimeout(ok, ms));

/** Motor que o teste dirige: fala quando mandam e termina quando mandam. */
function criarMotorDirigido() {
  const turnos: { falar: (trecho: string) => void; terminar: (texto: string) => void; parado: boolean }[] = [];
  const motor: Motor = (pedido) => {
    let resolver: (resultado: ResultadoMotor) => void = () => {};
    const fim = new Promise<ResultadoMotor>((ok) => {
      resolver = ok;
    });
    const turno = {
      falar: (trecho: string) => pedido.aoTexto(trecho),
      terminar: (texto: string) => resolver({ estado: 'completa', texto, sessao: pedido.sessao }),
      parado: false,
    };
    turnos.push(turno);
    return {
      fim,
      parar: () => {
        turno.parado = true;
        // Como um processo de verdade, o motor leva um tempo para sair depois do pedido de parada.
        setTimeout(() => resolver({ estado: 'parada', texto: 'até aqui', sessao: pedido.sessao }), 40);
      },
    };
  };
  return { motor, turnos };
}

const mensagensDe = (banco: Banco, botId: string) => listarMensagens(banco, botId, null, 10).mensagens;

it('a sessão nova recebe skill e memória pelo texto privado uma vez, fora do histórico do app', async () => {
  const banco = novoBanco();
  const { id, motor: motorId } = criarBot(banco, { nome: 'Autor', instrucoes: '', modelo: null });
  gravarPerfil(banco, id, { funcao: 'redacao', memoria: 'Preferência fictícia', skill: 'Só redija', titulo: 'Autor', proxima: '', versao: 0 });
  const entradas: PedidoMotor[] = [];
  const motor = despacharPorMotor({ [motorId]: (pedido) => {
    entradas.push(pedido);
    return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'Pronto', sessao: 'retomada' }) };
  } });
  const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 1, pastaDosBots: pasta });
  for (const texto of ['Primeira', 'Segunda']) {
    expect(turnos.iniciar(obterBot(banco, id)!, texto).ok).toBe(true);
    await esperar(() => !turnos.ativo(id));
  }
  expect(entradas[0]!.texto).toContain('Preferência fictícia');
  expect(entradas[0]!.texto).toContain('Só redija');
  expect(entradas[0]!.instrucoes).toBe('');
  expect(entradas[1]).toMatchObject({ texto: 'Segunda', sessao: 'retomada' });
  expect(JSON.stringify(mensagensDe(banco, id))).not.toMatch(/Preferência fictícia|Só redija/);
});

describe('texto de uma resposta em andamento', () => {
  it('um trecho seguido de silêncio vai para o banco no intervalo, sem esperar o trecho seguinte', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 4, pastaDosBots: pasta, intervaloGravacaoMs: 20 });
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
    expect(turnos.iniciar(bot, 'oi').ok).toBe(true);

    emCurso[0]!.falar('primeira parte');
    // O motor se cala: nenhum trecho novo vem empurrar a gravação.
    await esperar(() => mensagensDe(banco, bot.id)[1]?.texto === 'primeira parte');
    expect(mensagensDe(banco, bot.id)[1]?.estado).toBe('em_andamento');
    expect(turnos.ativo(bot.id)).toBe(true);

    // O mesmo vale para o trecho que chega depois de uma gravação.
    emCurso[0]!.falar(', e a segunda');
    await esperar(() => mensagensDe(banco, bot.id)[1]?.texto === 'primeira parte, e a segunda');

    emCurso[0]!.terminar('primeira parte, e a segunda. Fim.');
    await esperar(() => !turnos.ativo(bot.id));
    // Depois do fim, o relógio da gravação não escreve por cima da resposta concluída.
    await pausa(60);
    expect(mensagensDe(banco, bot.id)[1]).toMatchObject({ texto: 'primeira parte, e a segunda. Fim.', estado: 'completa' });
  });

  it('sem texto novo, não grava de novo', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 4, pastaDosBots: pasta, intervaloGravacaoMs: 15 });
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
    turnos.iniciar(bot, 'oi');
    emCurso[0]!.falar('uma vez só');
    await esperar(() => mensagensDe(banco, bot.id)[1]?.texto === 'uma vez só');

    const antes = Number((banco.prepare('SELECT total_changes() AS total').get() as { total: number }).total);
    await pausa(90);
    const depois = Number((banco.prepare('SELECT total_changes() AS total').get() as { total: number }).total);
    expect(depois).toBe(antes);
    emCurso[0]!.terminar('uma vez só');
    await esperar(() => !turnos.ativo(bot.id));
  });

  it('o texto de uma tarefa em andamento vai para o banco no intervalo', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 4, pastaDosBots: pasta, intervaloGravacaoMs: 20 });
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
    const criada = criarTarefa(banco, criarAmbiente(banco, { nome: 'Site' }).id, {
      botId: bot.id,
      templateId: null,
      titulo: 'Tarefa',
      descricao: '',
      prioridade: 1,
    });
    if (!criada.ok) throw new Error('a tarefa do teste não foi criada');
    const pronta = moverTarefa(banco, criada.tarefa.id, 'pronta');
    if (!pronta.ok) throw new Error('a tarefa do teste não foi para Pronta');
    const daTarefa = () => listarMensagensDaTarefa(banco, pronta.tarefa.id, null, 10).mensagens;

    const inicio = turnos.iniciarDaTarefa({ bot, tarefa: pronta.tarefa, pasta: path.join(pasta, 'ambiente'), instrucoes: '', texto: 'Tarefa' });
    expect(inicio.ok).toBe(true);
    expect(turnos.tarefaAtiva(bot.id)).toBe(pronta.tarefa.id);

    emCurso[0]!.falar('primeira parte');
    // O motor se cala: como na conversa, nenhum trecho novo vem empurrar a gravação.
    await esperar(() => daTarefa()[1]?.texto === 'primeira parte');
    expect(daTarefa()[1]).toMatchObject({ estado: 'em_andamento', tarefaId: pronta.tarefa.id, botId: bot.id });
    expect(obterTarefa(banco, pronta.tarefa.id)?.coluna).toBe('rodando');
    emCurso[0]!.falar(', e a segunda');
    await esperar(() => daTarefa()[1]?.texto === 'primeira parte, e a segunda');
    // Nada disso entra na conversa do bot.
    expect(mensagensDe(banco, bot.id)).toEqual([]);

    emCurso[0]!.terminar('primeira parte, e a segunda. Fim.');
    await esperar(() => !turnos.ativo(bot.id));
    expect(daTarefa()[1]).toMatchObject({ texto: 'primeira parte, e a segunda. Fim.', estado: 'completa' });
    expect(obterTarefa(banco, pronta.tarefa.id)).toMatchObject({ coluna: 'concluida', desfecho: 'completa' });
    expect(turnos.tarefaAtiva(bot.id)).toBeNull();
  });
});

describe('começo de uma tarefa', () => {
  it('é recusado com o bot ocupado, o ambiente ocupado, o limite cheio e o servidor saindo, nesta ordem, e a tarefa recusada fica em Pronta', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 2, pastaDosBots: pasta });
    const [a, b, c] = ['A', 'B', 'C'].map((nome) => criarBot(banco, { nome, instrucoes: '', modelo: null }));
    const [x, y] = ['X', 'Y'].map((nome) => criarAmbiente(banco, { nome }).id);
    const pronta = (botId: string, ambienteId: string) => {
      const criada = criarTarefa(banco, ambienteId, { botId, templateId: null, titulo: 'Tarefa', descricao: '', prioridade: 1 });
      if (!criada.ok) throw new Error('a tarefa do teste não foi criada');
      const movida = moverTarefa(banco, criada.tarefa.id, 'pronta');
      if (!movida.ok) throw new Error('a tarefa do teste não foi para Pronta');
      return movida.tarefa;
    };
    const comecar = (bot: typeof a, tarefa: ReturnType<typeof pronta>) => {
      const inicio = turnos.iniciarDaTarefa({ bot: bot!, tarefa, pasta: path.join(pasta, tarefa.ambienteId), instrucoes: '', texto: 'Tarefa' });
      return inicio.ok ? 'começou' : inicio.motivo;
    };
    const rodando = pronta(a!.id, x!);
    const doBotOcupado = pronta(a!.id, y!);
    const doAmbienteOcupado = pronta(b!.id, x!);
    const semVaga = pronta(c!.id, y!);
    const doAmbienteOcupadoSemVaga = pronta(c!.id, x!);

    expect(comecar(a, rodando)).toBe('começou');
    expect(turnos.ambienteOcupado(x!)).toBe(true);
    expect(turnos.ambienteOcupado(y!)).toBe(false);
    // O bot roda uma coisa por vez, mesmo em outro ambiente.
    expect(comecar(a, doBotOcupado)).toBe('turno_em_andamento');
    // A pasta do ambiente é de um turno por vez, mesmo com outro bot livre e com vaga no limite.
    expect(comecar(b, doAmbienteOcupado)).toBe('ambiente_ocupado');
    // O turno de conversa ocupa a outra vaga.
    expect(turnos.iniciar(b!, 'oi').ok).toBe(true);
    expect(comecar(c, semVaga)).toBe('limite_de_turnos');
    // Com mais de um motivo, vale o primeiro: o bot, depois o ambiente, depois a vaga.
    expect(comecar(b, doAmbienteOcupado)).toBe('turno_em_andamento');
    expect(comecar(c, doAmbienteOcupadoSemVaga)).toBe('ambiente_ocupado');

    // Nenhuma recusa gravou nada: as tarefas continuam na fila, sem tentativa nem mensagem.
    for (const tarefa of [doBotOcupado, doAmbienteOcupado, semVaga, doAmbienteOcupadoSemVaga]) {
      expect(obterTarefa(banco, tarefa.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
      expect(listarMensagensDaTarefa(banco, tarefa.id, null, 10).mensagens).toEqual([]);
    }
    expect(emCurso).toHaveLength(2);

    // Quando a tarefa termina, o ambiente e a vaga abrem.
    emCurso[0]!.terminar('feito');
    await esperar(() => !turnos.ativo(a!.id));
    expect(turnos.ambienteOcupado(x!)).toBe(false);
    expect(comecar(c, doAmbienteOcupadoSemVaga)).toBe('começou');

    // Com o servidor saindo, nada começa, qualquer que seja o resto.
    await turnos.pararTodos();
    expect(comecar(a, doBotOcupado)).toBe('servidor_encerrando');
    expect(obterTarefa(banco, doBotOcupado.id)).toMatchObject({ coluna: 'pronta', tentativas: 0 });
  });
});

describe('servidor saindo', () => {
  it('depois do pedido de parada, nenhum turno novo é aceito, e os que já rodavam fecham', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 4, pastaDosBots: pasta });
    const um = criarBot(banco, { nome: 'Um', instrucoes: '', modelo: null });
    const dois = criarBot(banco, { nome: 'Dois', instrucoes: '', modelo: null });
    expect(turnos.iniciar(um, 'a').ok).toBe(true);

    // O motor demora a parar: é nessa espera que um pedido novo chegava e era aceito.
    const parada = turnos.pararTodos();
    expect(emCurso[0]!.parado).toBe(true);
    expect(turnos.ativo(um.id)).toBe(true);
    expect(turnos.iniciar(dois, 'b')).toEqual({ ok: false, motivo: 'servidor_encerrando' });
    expect(turnos.iniciar(um, 'c')).toEqual({ ok: false, motivo: 'servidor_encerrando' });
    await parada;

    expect(mensagensDe(banco, um.id).map((m) => [m.papel, m.estado, m.texto])).toEqual([
      ['usuario', 'completa', 'a'],
      ['bot', 'parada', 'até aqui'],
    ]);
    // O turno recusado não deixou mensagem nem motor rodando.
    expect(mensagensDe(banco, dois.id)).toEqual([]);
    expect(emCurso).toHaveLength(1);
    expect(turnos.iniciar(dois, 'd')).toEqual({ ok: false, motivo: 'servidor_encerrando' });
  });

  it('do turno que não fecha no prazo, o texto que já chegou vai para o banco antes de ele ser fechado', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    // O intervalo é longo: sem a gravação do fim da parada, o trecho ficaria só na memória.
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 4, pastaDosBots: pasta, intervaloGravacaoMs: 60_000 });
    const bot = criarBot(banco, { nome: 'Lento', instrucoes: '', modelo: null });
    turnos.iniciar(bot, 'a');
    emCurso[0]!.falar('o que já tinha chegado');

    await turnos.pararTodos(5);

    expect(turnos.ativo(bot.id)).toBe(true);
    expect(mensagensDe(banco, bot.id)[1]).toMatchObject({ estado: 'em_andamento', texto: 'o que já tinha chegado' });
    await esperar(() => !turnos.ativo(bot.id));
  });
});

describe('vaga reservada para um turno que não é de bot', () => {
  it('conta no limite como um turno, e devolver abre a vaga e avisa quem espera, uma vez só', async () => {
    const banco = novoBanco();
    const { motor, turnos: emCurso } = criarMotorDirigido();
    let liberacoes = 0;
    const turnos = new GestorDeTurnos({
      banco,
      barramento: new Barramento(),
      motor,
      limite: 2,
      pastaDosBots: pasta,
      aoLiberar: () => {
        liberacoes += 1;
      },
    });
    const um = criarBot(banco, { nome: 'Um', instrucoes: '', modelo: null });
    const dois = criarBot(banco, { nome: 'Dois', instrucoes: '', modelo: null });
    const ambiente = criarAmbiente(banco, { nome: 'Site' }).id;
    const criada = criarTarefa(banco, ambiente, { botId: dois.id, templateId: null, titulo: 'T', descricao: '', prioridade: 1 });
    if (!criada.ok) throw new Error('a tarefa do teste não foi criada');
    moverTarefa(banco, criada.tarefa.id, 'pronta');
    const tarefa = obterTarefa(banco, criada.tarefa.id)!;
    const comecarTarefa = () => turnos.iniciarDaTarefa({ bot: dois, tarefa, pasta: path.join(pasta, 'amb-vaga'), instrucoes: '', texto: 'T' });

    const primeira = turnos.reservarVaga(() => {});
    const segunda = turnos.reservarVaga(() => {});
    expect(primeira).not.toBeNull();
    expect(segunda).not.toBeNull();
    // As duas vagas do limite estão reservadas: nem outra reserva, nem conversa, nem tarefa.
    expect(turnos.reservarVaga(() => {})).toBeNull();
    expect(turnos.iniciar(um, 'oi')).toEqual({ ok: false, motivo: 'limite_de_turnos' });
    expect(comecarTarefa()).toEqual({ ok: false, motivo: 'limite_de_turnos' });
    expect(emCurso).toHaveLength(0);
    expect(liberacoes).toBe(0);

    primeira!();
    expect(liberacoes).toBe(1);
    // Devolver de novo não abre uma vaga que não existe.
    primeira!();
    expect(liberacoes).toBe(1);
    expect(turnos.iniciar(um, 'oi').ok).toBe(true);
    // O turno do bot e a reserva que sobrou enchem o limite.
    expect(turnos.reservarVaga(() => {})).toBeNull();
    expect(comecarTarefa()).toEqual({ ok: false, motivo: 'limite_de_turnos' });
    segunda!();
    expect(liberacoes).toBe(2);
    expect(comecarTarefa().ok).toBe(true);
    expect(turnos.reservarVaga(() => {})).toBeNull();

    for (const turno of emCurso) turno.terminar('fim');
    await esperar(() => !turnos.ativo(um.id) && !turnos.ativo(dois.id));
  });

  it('com o servidor saindo, o turno da vaga é mandado parar e esperado, nenhuma vaga nova é dada e a devolução não chama ninguém', async () => {
    const banco = novoBanco();
    let liberacoes = 0;
    const turnos = new GestorDeTurnos({
      banco,
      barramento: new Barramento(),
      motor: criarMotorDirigido().motor,
      limite: 2,
      pastaDosBots: pasta,
      aoLiberar: () => {
        liberacoes += 1;
      },
    });
    let mandadoParar = 0;
    const vaga = turnos.reservarVaga(() => {
      mandadoParar += 1;
    })!;
    expect(turnos.saindo()).toBe(false);

    let parou = false;
    const parada = turnos.pararTodos().then(() => {
      parou = true;
    });
    expect(turnos.saindo()).toBe(true);
    expect(mandadoParar).toBe(1);
    expect(turnos.reservarVaga(() => {})).toBeNull();
    // A parada espera a vaga voltar, como espera o fecho de um turno.
    await pausa(30);
    expect(parou).toBe(false);
    vaga();
    await parada;
    expect(parou).toBe(true);
    expect(liberacoes).toBe(0);
  });

  it('a vaga que não volta no prazo não segura a saída do servidor', async () => {
    const turnos = new GestorDeTurnos({ banco: novoBanco(), barramento: new Barramento(), motor: criarMotorDirigido().motor, limite: 1, pastaDosBots: pasta });
    expect(turnos.reservarVaga(() => {})).not.toBeNull();
    await turnos.pararTodos(5);
    expect(turnos.saindo()).toBe(true);
  });

  it('a vaga de um bot revisor ocupa o bot e o ambiente, publica bot_salvo e responde ao parar do bot', () => {
    const banco = novoBanco();
    const barramento = new Barramento();
    const eventos: unknown[] = [];
    barramento.assinar(undefined, (item) => eventos.push(item.evento));
    const turnos = new GestorDeTurnos({ banco, barramento, motor: criarMotorDirigido().motor, limite: 3, pastaDosBots: pasta });
    const revisor = criarBot(banco, { nome: 'Revisor', instrucoes: '', modelo: null });
    const outro = criarBot(banco, { nome: 'Outro', instrucoes: '', modelo: null });
    const ambiente = criarAmbiente(banco, { nome: 'Site' }).id;
    const criada = criarTarefa(banco, ambiente, { botId: outro.id, templateId: null, titulo: 'T', descricao: '', prioridade: 1 });
    if (!criada.ok) throw new Error('esperava criar');
    moverTarefa(banco, criada.tarefa.id, 'pronta');
    const tarefa = obterTarefa(banco, criada.tarefa.id)!;

    let parado = 0;
    const vaga = turnos.reservarVaga(
      () => {
        parado += 1;
      },
      { botId: revisor.id, ambienteId: ambiente, tarefaId: tarefa.id },
    );
    expect(vaga).not.toBeNull();
    expect(turnos.ativo(revisor.id)).toBe(true);
    expect(turnos.tarefaAtiva(revisor.id)).toBe(tarefa.id);
    expect(turnos.ambienteOcupado(ambiente)).toBe(true);
    expect(turnos.iniciar(revisor, 'oi')).toEqual({ ok: false, motivo: 'turno_em_andamento' });
    expect(turnos.iniciarDaTarefa({ bot: outro, tarefa, pasta: path.join(pasta, 'amb-r'), instrucoes: '', texto: 'T' })).toEqual({
      ok: false,
      motivo: 'ambiente_ocupado',
    });
    // Outra reserva para o mesmo bot ou mesmo ambiente é recusada.
    expect(turnos.reservarVaga(() => {}, { botId: revisor.id })).toBeNull();
    expect(turnos.reservarVaga(() => {}, { ambienteId: ambiente })).toBeNull();
    // Parar o bot aciona o `parar` da reserva; `pararTarefa` continua só para a tentativa rodando.
    expect(turnos.pararTarefa(tarefa.id, 1)).toBe('sem_turno_ativo');
    expect(turnos.parar(revisor.id)).toBe(true);
    expect(parado).toBe(1);
    expect(eventos).toEqual([
      expect.objectContaining({ tipo: 'bot_salvo', bot: expect.objectContaining({ id: revisor.id, turnoAtivo: true, tarefaAtiva: tarefa.id }) }),
    ]);

    vaga!();
    expect(turnos.ativo(revisor.id)).toBe(false);
    expect(turnos.tarefaAtiva(revisor.id)).toBeNull();
    expect(turnos.ambienteOcupado(ambiente)).toBe(false);
    expect(eventos).toHaveLength(2);
    expect(eventos[1]).toMatchObject({ tipo: 'bot_salvo', bot: { id: revisor.id, turnoAtivo: false, tarefaAtiva: null } });
  });
});

describe('começo de turno que falha', () => {
  function comAprovacoes(banco: Banco, motor: Motor) {
    const barramento = new Barramento();
    const ganchos = new Ganchos();
    const tokens: string[] = [];
    const registrar = ganchos.registrar.bind(ganchos);
    ganchos.registrar = (turno) => {
      const token = registrar(turno);
      tokens.push(token);
      return token;
    };
    const turnos = new GestorDeTurnos({
      banco,
      barramento,
      motor,
      limite: 4,
      pastaDosBots: pasta,
      aprovacoes: { ganchos, aprovacoes: new GestorDeAprovacoes({ banco, barramento }), comando: 'gancho de teste', porta: 1 },
    });
    const tipos: string[] = [];
    barramento.assinar(undefined, (item) => tipos.push(item.evento.tipo));
    return { turnos, ganchos, tokens, tipos };
  }

  it('se a resposta em andamento não entra no banco, a mensagem da pessoa também não fica', async () => {
    const banco = novoBanco();
    const { turnos, tokens } = comAprovacoes(banco, criarMotorSimulado({ atrasoMs: 1 }));
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
    banco.exec(`CREATE TRIGGER falha_na_resposta BEFORE INSERT ON mensagens WHEN NEW.papel = 'bot'
      BEGIN SELECT RAISE(ABORT, 'falha injetada na segunda gravação'); END`);

    expect(() => turnos.iniciar(bot, 'oi')).toThrow(/falha injetada/);
    expect(mensagensDe(banco, bot.id)).toEqual([]);
    expect(turnos.ativo(bot.id)).toBe(false);
    expect(tokens).toEqual([]);

    // Passado o defeito, o bot aceita o turno, e a conversa começa do primeiro número.
    banco.exec('DROP TRIGGER falha_na_resposta');
    const inicio = turnos.iniciar(bot, 'oi de novo');
    expect(inicio.ok && [inicio.usuario.seq, inicio.bot.seq]).toEqual([1, 2]);
    await esperar(() => !turnos.ativo(bot.id));
  });

  it('se o motor quebra ao iniciar, a resposta fica como falha, o token do gancho some e o bot aceita o turno seguinte', async () => {
    const banco = novoBanco();
    let chamadas = 0;
    const simulado = criarMotorSimulado({ atrasoMs: 1 });
    const motor: Motor = (pedido) => {
      chamadas += 1;
      if (chamadas === 1) throw new Error('o driver quebrou ao subir o processo');
      return simulado(pedido);
    };
    const { turnos, ganchos, tokens, tipos } = comAprovacoes(banco, motor);
    const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });

    const inicio = turnos.iniciar(bot, 'oi');
    expect(inicio.ok).toBe(true);
    await esperar(() => !turnos.ativo(bot.id));
    expect(mensagensDe(banco, bot.id).map((m) => [m.papel, m.estado])).toEqual([
      ['usuario', 'completa'],
      ['bot', 'falhou'],
    ]);
    expect(mensagensDe(banco, bot.id)[1]?.texto).toBe('O motor não conseguiu começar este turno.');
    // Quem acompanha pelo fluxo de eventos vê o turno abrir e fechar, como qualquer outro.
    expect(tipos).toEqual(['turno_iniciado', 'turno_terminado']);
    expect(tokens).toHaveLength(1);
    expect(ganchos.obter(tokens[0]!)).toBeUndefined();
    if (inicio.ok) expect(turnos.textoParcial(inicio.bot.id)).toBeUndefined();

    expect(turnos.iniciar(bot, 'de novo').ok).toBe(true);
    await esperar(() => !turnos.ativo(bot.id));
    expect(mensagensDe(banco, bot.id).map((m) => m.estado)).toEqual(['completa', 'falhou', 'completa', 'completa']);
  });
});

describe('sessão do motor', () => {
  it('o turno que termina sem sessão apaga a anterior, e o seguinte pede uma conversa nova', async () => {
    const banco = novoBanco();
    // Como um driver que corta o turno: a falha volta sem a sessão, para o que agiu sem pedido não voltar ao modelo.
    const resultados: ResultadoMotor[] = [
      { estado: 'completa', texto: 'um', sessao: 'conversa-1' },
      { estado: 'falhou', texto: '[awikabot] Turno interrompido: teste.', sessao: null },
      { estado: 'completa', texto: 'três', sessao: 'conversa-2' },
    ];
    const pedidas: (string | null)[] = [];
    const motor: Motor = (pedido) => {
      pedidas.push(pedido.sessao);
      const resultado = resultados[pedidas.length - 1];
      if (!resultado) throw new Error('turno a mais');
      return { parar: () => {}, fim: Promise.resolve(resultado) };
    };
    const turnos = new GestorDeTurnos({ banco, barramento: new Barramento(), motor, limite: 4, pastaDosBots: pasta });
    const { id } = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
    for (const texto of ['um', 'dois', 'três']) {
      const bot = obterBot(banco, id);
      if (!bot) throw new Error('o bot sumiu');
      expect(turnos.iniciar(bot, texto).ok).toBe(true);
      await esperar(() => !turnos.ativo(id));
    }
    expect(pedidas).toEqual([null, 'conversa-1', null]);
    expect(obterBot(banco, id)?.sessaoMotor).toBe('conversa-2');
  });

  it('habilita mcpGoogle no pedido e no gancho apenas para bot com permissão Google ativa', async () => {
    const banco = novoBanco();
    const ganchos = new Ganchos();
    const aprovacoes = new GestorDeAprovacoes({ banco, barramento: new Barramento() });
    const google = new GestorIntegracaoGoogle({ banco, pastaCredenciais: path.join(pasta, 'google-turnos') });
    const botCom = criarBot(banco, { nome: 'ComGoogle', instrucoes: '', modelo: null });
    const botSem = criarBot(banco, { nome: 'SemGoogle', instrucoes: '', modelo: null });
    google.atualizarPermissoesDoBot(botCom.id, [{ servico: 'calendar', leitura: true, escrita: false }]);

    const vistos: { botId: string; mcpGoogle: boolean | undefined; ganchoGoogle: boolean | undefined }[] = [];
    const motor: Motor = (pedido) => {
      const reg = pedido.gancho ? ganchos.obter(pedido.gancho.token) : undefined;
      vistos.push({
        botId: pedido.escopo?.botId ?? '',
        mcpGoogle: pedido.mcpGoogle,
        ganchoGoogle: reg && !('decisor' in reg) ? reg.googleHabilitado : undefined,
      });
      return { parar: () => {}, fim: Promise.resolve({ estado: 'completa', texto: 'ok', sessao: null }) };
    };
    const turnos = new GestorDeTurnos({
      banco,
      barramento: new Barramento(),
      motor,
      limite: 4,
      pastaDosBots: pasta,
      aprovacoes: { ganchos, aprovacoes, comando: 'gancho', porta: 8791 },
    });

    expect(turnos.iniciar(botCom, 'oi').ok).toBe(true);
    await esperar(() => !turnos.ativo(botCom.id));
    expect(turnos.iniciar(botSem, 'oi').ok).toBe(true);
    await esperar(() => !turnos.ativo(botSem.id));

    const ambiente = criarAmbiente(banco, { nome: 'AmbGoogle' });
    const criada = criarTarefa(banco, ambiente.id, { botId: botCom.id, templateId: null, titulo: 'Agenda', descricao: '', prioridade: 1 });
    if (!criada.ok) throw new Error('tarefa não criada');
    const pronta = moverTarefa(banco, criada.tarefa.id, 'pronta');
    if (!pronta.ok) throw new Error('tarefa não foi para pronta');
    expect(turnos.iniciarDaTarefa({ bot: botCom, tarefa: pronta.tarefa, pasta, instrucoes: '', texto: 'Agenda' }).ok).toBe(true);
    await esperar(() => !turnos.ativo(botCom.id));

    expect(vistos).toEqual([
      { botId: botCom.id, mcpGoogle: true, ganchoGoogle: true },
      { botId: botSem.id, mcpGoogle: undefined, ganchoGoogle: undefined },
      { botId: botCom.id, mcpGoogle: true, ganchoGoogle: true },
    ]);
    google.encerrar();
  });
});
