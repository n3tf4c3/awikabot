import { mkdtempSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { ESPERA_APROVACAO_MS, normalizarCodigoPareamento, type Aprovacao } from '@awikabot/core';
import { criarAmbiente } from './ambientes';
import { AvisoPush, CANAL_DE_APROVACOES, VALIDADE_DO_AVISO_DA_REVISAO_MS, type Buscar, type MensagemDeAviso } from './aviso';
import { abrirBanco, type Banco } from './banco';
import { criarBot } from './bots';
import { autenticar, criarCodigo, enderecosDeAviso, gravarEnderecoDeAviso, parear, revogar, revogarTodos } from './dispositivos';

const ENDERECO_A = 'ExponentPushToken[aaaaaaaaaaaaaaaaaaaaaa]';
const ENDERECO_B = 'ExponentPushToken[bbbbbbbbbbbbbbbbbbbbbb]';

function montar() {
  const banco = abrirBanco(':memory:');
  const aparelho = (nome: string) => parear(banco, normalizarCodigoPareamento(criarCodigo(banco)), nome)!.dispositivo.id;
  const bot = criarBot(banco, { nome: 'Scout', instrucoes: '', modelo: null });
  return { banco, aparelho, bot };
}

function pedido(botId: string): Aprovacao {
  return {
    id: 'aprovacao0000001',
    botId,
    mensagemId: 'mensagem00000001',
    ferramenta: 'Bash',
    resumo: 'cat /data/segredo && rm -rf build',
    estado: 'pendente',
    criadaEm: 1,
    resolvidaEm: null,
    tarefaId: null,
  };
}

/** Um serviço de push de mentira: guarda o que recebeu e responde o que o teste mandar. */
function servico(responder: (mensagens: MensagemDeAviso[]) => Response | Promise<Response>) {
  const recebidos: { endereco: string; pedido: RequestInit; mensagens: MensagemDeAviso[] }[] = [];
  const buscar: Buscar = async (endereco, pedido) => {
    const mensagens = JSON.parse(String(pedido.body)) as MensagemDeAviso[];
    recebidos.push({ endereco, pedido, mensagens });
    return responder(mensagens);
  };
  return { recebidos, buscar };
}

const tudoCerto = (mensagens: MensagemDeAviso[]) => Response.json({ data: mensagens.map((_, i) => ({ status: 'ok', id: `recibo-${i}` })) });

/** Um serviço de push que segura cada resposta até o teste soltar. */
function servicoQueSegura() {
  const soltar: (() => void)[] = [];
  const { recebidos, buscar } = servico(
    (mensagens) =>
      new Promise<Response>((ok) => {
        soltar.push(() => ok(tudoCerto(mensagens)));
      }),
  );
  return { recebidos, buscar, soltar };
}

const esperarQue = async (condicao: () => boolean): Promise<void> => {
  for (let i = 0; i < 200 && !condicao(); i += 1) await new Promise((ok) => setTimeout(ok, 5));
  expect(condicao()).toBe(true);
};

describe('aviso de pedido de aprovação', () => {
  it('avisa cada aparelho com endereço, só com o nome do bot, e nada do pedido', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    gravarEnderecoDeAviso(banco, aparelho('Tablet'), ENDERECO_B);
    aparelho('Computador, sem endereço');
    const { recebidos, buscar } = servico(tudoCerto);

    expect(await new AvisoPush({ banco, endereco: 'https://servico.teste/push', buscar }).avisarPedido(pedido(bot.id))).toBe(2);

    expect(recebidos).toHaveLength(1);
    expect(recebidos[0]?.endereco).toBe('https://servico.teste/push');
    expect(recebidos[0]?.pedido.method).toBe('POST');
    expect(recebidos[0]?.mensagens).toEqual(
      [ENDERECO_A, ENDERECO_B].map((to) => ({
        to,
        title: 'Scout pede aprovação',
        body: 'Abra o awikabot para ver o pedido e decidir.',
        data: { botId: bot.id },
        sound: 'default',
        priority: 'high',
        channelId: CANAL_DE_APROVACOES,
        ttl: ESPERA_APROVACAO_MS / 1000,
      })),
    );
    // O que vai ao terceiro não leva o pedido: nem a ferramenta, nem o comando, nem o id dele.
    const enviado = String(recebidos[0]?.pedido.body);
    for (const segredo of ['Bash', 'segredo', 'rm -rf', 'aprovacao0000001', 'mensagem00000001']) expect(enviado).not.toContain(segredo);
  });

  it('sem nenhum endereço, não fala com o serviço', async () => {
    const { banco, aparelho, bot } = montar();
    aparelho('Celular');
    const { recebidos, buscar } = servico(tudoCerto);
    expect(await new AvisoPush({ banco, buscar }).avisarPedido(pedido(bot.id))).toBe(0);
    expect(recebidos).toEqual([]);
  });

  it('aparelho revogado não é avisado, nem um a um, nem todos de uma vez', async () => {
    const { banco, aparelho, bot } = montar();
    const celular = aparelho('Celular');
    const tablet = aparelho('Tablet');
    gravarEnderecoDeAviso(banco, celular, ENDERECO_A);
    gravarEnderecoDeAviso(banco, tablet, ENDERECO_B);

    revogar(banco, celular);
    expect(enderecosDeAviso(banco)).toEqual([{ dispositivoId: tablet, endereco: ENDERECO_B }]);
    // Revogado, ele não volta a gravar endereço.
    gravarEnderecoDeAviso(banco, celular, ENDERECO_A);
    expect(enderecosDeAviso(banco).map((destino) => destino.endereco)).toEqual([ENDERECO_B]);

    revogarTodos(banco);
    expect(enderecosDeAviso(banco)).toEqual([]);
    const { recebidos, buscar } = servico(tudoCerto);
    expect(await new AvisoPush({ banco, buscar }).avisarPedido(pedido(bot.id))).toBe(0);
    expect(recebidos).toEqual([]);
  });

  it('o mesmo celular pareado de novo é avisado uma vez só', () => {
    const { banco, aparelho } = montar();
    const antigo = aparelho('Celular');
    const novo = aparelho('Celular, de novo');
    gravarEnderecoDeAviso(banco, antigo, ENDERECO_A);
    gravarEnderecoDeAviso(banco, novo, ENDERECO_A);
    expect(enderecosDeAviso(banco)).toEqual([{ dispositivoId: novo, endereco: ENDERECO_A }]);
    gravarEnderecoDeAviso(banco, novo, null);
    expect(enderecosDeAviso(banco)).toEqual([]);
  });

  it('o pareamento já revogado não tira o endereço do pareamento novo do mesmo celular', () => {
    const { banco, aparelho } = montar();
    const antigo = aparelho('Celular');
    gravarEnderecoDeAviso(banco, antigo, ENDERECO_A);
    // O celular é despareado e pareado de novo, e o pareamento novo deixa o mesmo endereço.
    revogar(banco, antigo);
    const novo = aparelho('Celular, de novo');
    expect(gravarEnderecoDeAviso(banco, novo, ENDERECO_A)).toBe(true);
    // Chega agora a gravação atrasada do pareamento antigo: é recusada sem mexer em nada.
    expect(gravarEnderecoDeAviso(banco, antigo, ENDERECO_A)).toBe(false);
    expect(gravarEnderecoDeAviso(banco, antigo, null)).toBe(false);
    expect(enderecosDeAviso(banco)).toEqual([{ dispositivoId: novo, endereco: ENDERECO_A }]);
  });

  it('o endereço que o serviço diz não existir mais é esquecido; os outros ficam', async () => {
    const { banco, aparelho, bot } = montar();
    const celular = aparelho('Celular');
    const tablet = aparelho('Tablet');
    gravarEnderecoDeAviso(banco, celular, ENDERECO_A);
    gravarEnderecoDeAviso(banco, tablet, ENDERECO_B);
    // Os recibos vêm na ordem dos avisos: o do celular diz que o endereço não existe mais.
    const { buscar } = servico((mensagens) =>
      Response.json({
        data: mensagens.map((mensagem) =>
          mensagem.to === ENDERECO_A ? { status: 'error', message: 'não existe', details: { error: 'DeviceNotRegistered' } } : { status: 'ok', id: 'x' },
        ),
      }),
    );
    expect(await new AvisoPush({ banco, buscar }).avisarPedido(pedido(bot.id))).toBe(1);
    expect(enderecosDeAviso(banco)).toEqual([{ dispositivoId: tablet, endereco: ENDERECO_B }]);
  });

  it.each([
    ['o serviço fora do ar', () => Promise.reject(new TypeError('fetch failed'))],
    ['o serviço demorando além do prazo', () => new Promise<Response>(() => {})],
    ['uma recusa do serviço', () => new Response('erro', { status: 500 })],
    ['uma resposta que não é JSON', () => new Response('<html>', { status: 200 })],
    ['uma resposta sem a lista de recibos', () => Response.json({ errors: [{ code: 'X' }] })],
  ])('%s não derruba nada e não apaga endereço', async (_caso, responder) => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const buscar: Buscar = async (_endereco, pedidoHttp) => {
      const promessa = responder();
      // O prazo de verdade é o do sinal: quem demora é cortado por ele.
      return Promise.race([
        promessa,
        new Promise<Response>((_ok, falha) => pedidoHttp.signal?.addEventListener('abort', () => falha(pedidoHttp.signal?.reason))),
      ]);
    };
    await expect(new AvisoPush({ banco, buscar, prazoMs: 50 }).avisarPedido(pedido(bot.id))).resolves.toBe(0);
    expect(enderecosDeAviso(banco)).toHaveLength(1);
  });

  it('pedido de um bot que já não existe avisa com um nome genérico', async () => {
    const { banco, aparelho } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const { recebidos, buscar } = servico(tudoCerto);
    await new AvisoPush({ banco, buscar }).avisarPedido(pedido('botbotbotbotbot9'));
    expect(recebidos[0]?.mensagens[0]?.title).toBe('Um bot pede aprovação');
  });
});

describe('banco de antes do endereço de aviso', () => {
  it('ganha a coluna ao abrir, com os aparelhos como estavam e sem endereço', () => {
    const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-aviso-'));
    try {
      const arquivo = path.join(pasta, 'awikabot.db');
      const antigo: Banco = abrirBanco(arquivo, 4);
      const token = parear(antigo, normalizarCodigoPareamento(criarCodigo(antigo)), 'Celular')!;
      antigo.close();

      const banco = abrirBanco(arquivo);
      try {
        expect(autenticar(banco, token.token)?.id).toBe(token.dispositivo.id);
        expect(enderecosDeAviso(banco)).toEqual([]);
        gravarEnderecoDeAviso(banco, token.dispositivo.id, ENDERECO_A);
        expect(enderecosDeAviso(banco)).toEqual([{ dispositivoId: token.dispositivo.id, endereco: ENDERECO_A }]);
      } finally {
        banco.close();
      }
    } finally {
      rmSync(pasta, { recursive: true, force: true });
    }
  });
});

describe('lotes e fila do aviso push', () => {
  it('cada lote confere os aparelhos de novo: o revogado durante o lote anterior não recebe', async () => {
    const { banco, aparelho, bot } = montar();
    const aparelhos = Array.from({ length: 102 }, (_, i) => {
      const id = aparelho(`Aparelho ${i}`);
      gravarEnderecoDeAviso(banco, id, `ExponentPushToken[lote${String(i).padStart(18, '0')}]`);
      return id;
    });
    const { recebidos, buscar, soltar } = servicoQueSegura();
    const envio = new AvisoPush({ banco, buscar }).avisarPedido(pedido(bot.id));

    // O primeiro lote, de cem, está no serviço; o último aparelho é revogado enquanto isso.
    await esperarQue(() => recebidos.length === 1);
    expect(recebidos[0]!.mensagens).toHaveLength(100);
    revogar(banco, aparelhos[101]!);
    soltar[0]!();

    await esperarQue(() => recebidos.length === 2);
    soltar[1]!();
    await envio;
    expect(recebidos[1]!.mensagens.map((mensagem) => mensagem.to)).toEqual([`ExponentPushToken[lote${String(100).padStart(18, '0')}]`]);
  });

  it('avisa no máximo dois pedidos ao mesmo tempo; os outros esperam a vez', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const { recebidos, buscar, soltar } = servicoQueSegura();
    const aviso = new AvisoPush({ banco, buscar });
    const envios = Array.from({ length: 5 }, (_, i) => aviso.avisarPedido({ ...pedido(bot.id), id: `aprovacao000000${i}`, criadaEm: Date.now() }));

    await esperarQue(() => recebidos.length === 2);
    await new Promise((ok) => setTimeout(ok, 20));
    expect(recebidos).toHaveLength(2);
    // Cada resposta que volta libera a vez de um pedido que esperava.
    for (let solto = 0; solto < 5; solto += 1) {
      await esperarQue(() => soltar.length > solto);
      soltar[solto]!();
    }
    expect(await Promise.all(envios)).toEqual([1, 1, 1, 1, 1]);
    expect(recebidos).toHaveLength(5);
  });

  it('com a fila cheia, o aviso do pedido novo é descartado na hora', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const { recebidos, buscar, soltar } = servicoQueSegura();
    const aviso = new AvisoPush({ banco, buscar, simultaneos: 1, esperaMaxima: 1 });
    const recente = (id: string) => ({ ...pedido(bot.id), id, criadaEm: Date.now() });
    const primeiro = aviso.avisarPedido(recente('aprovacao0000001'));
    const segundo = aviso.avisarPedido(recente('aprovacao0000002'));
    await expect(aviso.avisarPedido(recente('aprovacao0000003'))).resolves.toBe(0);

    await esperarQue(() => soltar.length === 1);
    soltar[0]!();
    await esperarQue(() => soltar.length === 2);
    soltar[1]!();
    expect([await primeiro, await segundo]).toEqual([1, 1]);
    expect(recebidos).toHaveLength(2);
  });

  it('o pedido que vence enquanto espera a vez não é avisado', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    let agora = 1;
    const { recebidos, buscar, soltar } = servicoQueSegura();
    const aviso = new AvisoPush({ banco, buscar, simultaneos: 1, agora: () => agora });
    const primeiro = aviso.avisarPedido(pedido(bot.id));
    const vencido = aviso.avisarPedido({ ...pedido(bot.id), id: 'aprovacao0000002' });

    await esperarQue(() => soltar.length === 1);
    // O prazo do pedido passa enquanto o primeiro aviso está no serviço.
    agora = 1 + ESPERA_APROVACAO_MS;
    soltar[0]!();
    expect(await primeiro).toBe(1);
    expect(await vencido).toBe(0);
    expect(recebidos).toHaveLength(1);
  });
});

describe('aviso de tarefa que espera a revisão da pessoa', () => {
  /** Uma tarefa em Revisão, gravada como a esteira a deixa quando a revisão para na pessoa. */
  function tarefaNaRevisao(banco: Banco, botId: string, desfecho = 'revisao_sem_acordo', id = 'tarefa0000000001') {
    const ambienteId = banco.prepare('SELECT id FROM ambientes LIMIT 1').get()?.id ?? criarAmbiente(banco, { nome: 'Site do cliente Acme' }).id;
    banco
      .prepare(
        `INSERT INTO tarefas (id, ambiente_id, bot_id, titulo, descricao, prioridade, coluna, desfecho, nota_da_revisao, criada_em, atualizada_em)
         VALUES (?, ?, ?, 'Trocar a senha do painel', 'A senha nova é hunter2.', 1, 'revisao', ?, 'Falta o teste do login.', 1, 1)`,
      )
      .run(id, ambienteId as string, botId, desfecho);
    return { id, botId };
  }

  it('avisa cada aparelho só com o nome do bot e os ids do bot e da tarefa: sem título, sem descrição e sem o que o juiz disse', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    gravarEnderecoDeAviso(banco, aparelho('Tablet'), ENDERECO_B);
    const tarefa = tarefaNaRevisao(banco, bot.id);
    const { recebidos, buscar } = servico(tudoCerto);

    expect(await new AvisoPush({ banco, endereco: 'https://servico.teste/push', buscar }).avisarRevisao(tarefa)).toBe(2);

    expect(recebidos).toHaveLength(1);
    expect(recebidos[0]?.mensagens).toEqual(
      [ENDERECO_A, ENDERECO_B].map((to) => ({
        to,
        title: 'Scout espera a sua revisão',
        body: 'Abra o awikabot para ver a entrega e decidir.',
        data: { botId: bot.id, tarefaId: tarefa.id },
        sound: 'default',
        priority: 'high',
        channelId: CANAL_DE_APROVACOES,
        ttl: VALIDADE_DO_AVISO_DA_REVISAO_MS / 1000,
      })),
    );
    // O que vai ao terceiro não leva a tarefa: nem o título, nem a descrição, nem a nota da revisão, nem o ambiente.
    const enviado = String(recebidos[0]?.pedido.body);
    for (const conteudo of ['senha', 'painel', 'hunter2', 'teste do login', 'Acme', 'revisao_sem_acordo']) expect(enviado).not.toContain(conteudo);
  });

  it('a tarefa inteira, como a esteira a entrega, não muda o que sai: só os ids são lidos', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const tarefa = { ...tarefaNaRevisao(banco, bot.id), titulo: 'Trocar a senha do painel', descricao: 'A senha nova é hunter2.' };
    const { recebidos, buscar } = servico(tudoCerto);
    expect(await new AvisoPush({ banco, buscar }).avisarRevisao(tarefa)).toBe(1);
    expect(Object.keys(recebidos[0]!.mensagens[0]!).sort()).toEqual(['body', 'channelId', 'data', 'priority', 'sound', 'title', 'to', 'ttl']);
    expect(recebidos[0]!.mensagens[0]!.data).toEqual({ botId: bot.id, tarefaId: tarefa.id });
    expect(String(recebidos[0]!.pedido.body)).not.toContain('hunter2');
  });

  it('a tarefa que já não espera a pessoa não é avisada: aprovada, devolvida, arquivada, com o juiz ou que não existe', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const { recebidos, buscar } = servico(tudoCerto);
    const aviso = new AvisoPush({ banco, buscar });
    const tarefa = tarefaNaRevisao(banco, bot.id);

    for (const mudanca of [
      "coluna = 'concluida', desfecho = 'completa'",
      "coluna = 'backlog'",
      "coluna = 'revisao', desfecho = 'revisao_sem_acordo', arquivada_em = 5",
      "coluna = 'revisao', desfecho = 'completa', arquivada_em = NULL",
    ]) {
      banco.exec(`UPDATE tarefas SET ${mudanca} WHERE id = '${tarefa.id}'`);
      expect(await aviso.avisarRevisao(tarefa), mudanca).toBe(0);
    }
    expect(await aviso.avisarRevisao({ id: 'tarefaquenaoha01', botId: bot.id })).toBe(0);
    expect(recebidos).toEqual([]);
  });

  it('a tarefa que a pessoa resolve enquanto o aviso espera a vez não é avisada', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const { recebidos, buscar, soltar } = servicoQueSegura();
    const aviso = new AvisoPush({ banco, buscar, simultaneos: 1 });
    const primeira = tarefaNaRevisao(banco, bot.id);
    const segunda = tarefaNaRevisao(banco, bot.id, 'revisao_sem_decisao', 'tarefa0000000002');
    const daPrimeira = aviso.avisarRevisao(primeira);
    const daSegunda = aviso.avisarRevisao(segunda);

    await esperarQue(() => soltar.length === 1);
    // A pessoa aprova a segunda no desktop enquanto o aviso da primeira está no serviço.
    banco.exec(`UPDATE tarefas SET coluna = 'concluida', desfecho = 'completa' WHERE id = '${segunda.id}'`);
    soltar[0]!();
    expect([await daPrimeira, await daSegunda]).toEqual([1, 0]);
    expect(recebidos).toHaveLength(1);
  });

  it('os dois avisos dividem a mesma fila, e a falha do serviço não vira erro', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const tarefa = tarefaNaRevisao(banco, bot.id);
    const seguro = servicoQueSegura();
    const aviso = new AvisoPush({ banco, buscar: seguro.buscar, simultaneos: 1, esperaMaxima: 1 });
    const doPedido = aviso.avisarPedido({ ...pedido(bot.id), criadaEm: Date.now() });
    const daRevisao = aviso.avisarRevisao(tarefa);
    // A fila está cheia com um pedido saindo e uma revisão esperando: o terceiro aviso é descartado.
    await expect(aviso.avisarRevisao(tarefa)).resolves.toBe(0);
    await esperarQue(() => seguro.soltar.length === 1);
    seguro.soltar[0]!();
    await esperarQue(() => seguro.soltar.length === 2);
    seguro.soltar[1]!();
    expect([await doPedido, await daRevisao]).toEqual([1, 1]);
    expect(seguro.recebidos.map((recebido) => recebido.mensagens[0]!.title)).toEqual(['Scout pede aprovação', 'Scout espera a sua revisão']);

    const quebrado = servico(() => new Response('fora do ar', { status: 503 }));
    await expect(new AvisoPush({ banco, buscar: quebrado.buscar }).avisarRevisao(tarefa)).resolves.toBe(0);
  });

  it('com o banco já fechado, na saída do servidor, o aviso não sai nem quebra', async () => {
    const { banco, aparelho, bot } = montar();
    gravarEnderecoDeAviso(banco, aparelho('Celular'), ENDERECO_A);
    const tarefa = tarefaNaRevisao(banco, bot.id);
    const { recebidos, buscar } = servico(tudoCerto);
    const aviso = new AvisoPush({ banco, buscar });
    banco.close();
    await expect(aviso.avisarRevisao(tarefa)).resolves.toBe(0);
    await expect(aviso.avisarPedido(pedido(bot.id))).resolves.toBe(0);
    expect(recebidos).toEqual([]);
  });
});
