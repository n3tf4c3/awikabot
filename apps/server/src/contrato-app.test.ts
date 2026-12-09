// O cliente do app (apps/mobile/src/lib) falando com o servidor de verdade, pela rede.
// Os testes do app usam respostas de mentira; este prova que os dois lados concordam.
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';
import { serve } from '@hono/node-server';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { EsquemaAmbiente, EsquemaEsteira, EsquemaListaMensagens, EsquemaTarefa, type Aprovacao, type Evento } from '@awikabot/core';
import { criarApi, type Api, type Buscar } from '../../mobile/src/lib/api';
import { aprovacoesDoBot, ehAprovacao, intercalarAprovacoes, situacaoDoBot } from '../../mobile/src/lib/aprovacoes';
import { prepararAviso, type Permissao, type RecursosDoAviso } from '../../mobile/src/lib/aviso-push';
import { motoresParaCriar, opcoesDeModelo } from '../../mobile/src/lib/catalogo';
import { mensagensVisiveis, precisaRecarregar } from '../../mobile/src/lib/conversa';
import { criarArmazemDados } from '../../mobile/src/lib/dados';
import { CODIGOS_DO_APP, ErroApi, mensagemDeErro, temCodigo } from '../../mobile/src/lib/erros';
import { iniciarFluxoEventos, type BuscarFluxo, type FluxoEventos } from '../../mobile/src/lib/fluxo-eventos';
import { CAMPOS_BOT_VAZIOS, camposDoBot, edicaoDoBot, validarBot } from '../../mobile/src/lib/formulario-bot';
import { criarOperacoes } from '../../mobile/src/lib/operacoes';
import { linhasDePendencias } from '../../mobile/src/lib/pendencias';
import { criarRecarga } from '../../mobile/src/lib/recarga';
import type { Sessao } from '../../mobile/src/lib/sessao';
import { AcessosDosMotores } from './acessos';
import { criarApp } from './app';
import { GestorDeAprovacoes } from './aprovacoes';
import { AvisoPush, type MensagemDeAviso } from './aviso';
import { abrirBanco } from './banco';
import { CATALOGO } from './catalogo';
import { criarCodigo, enderecosDeAviso, LimitadorDeTentativas } from './dispositivos';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { criarAppDoGancho, Ganchos } from './gancho';
import { comAcesso } from './motor';
import { criarMotorSimulado, USO_SIMULADO } from './motor-simulado';
import { GestorDeTurnos } from './turnos';

const pasta = mkdtempSync(path.join(os.tmpdir(), 'awikabot-contrato-'));
const banco = abrirBanco(':memory:');
const barramento = new Barramento();
const aprovacoes = new GestorDeAprovacoes({ banco, barramento });
const ganchos = new Ganchos();
const servidorDoGancho = serve({ fetch: criarAppDoGancho({ ganchos, aprovacoes }).fetch, hostname: '127.0.0.1', port: 0 }) as Server;
await new Promise<void>((pronto) => servidorDoGancho.once('listening', () => pronto()));
// Os acessos como em produção, numa pasta do teste: a chave de um motor é guardada aqui, e o login da
// assinatura, que não existe, ficaria na pasta `casa`.
const casa = path.join(pasta, 'casa');
const acessos = new AcessosDosMotores({
  pasta: path.join(pasta, 'acessos'),
  catalogo: CATALOGO,
  ambientes: Object.fromEntries(CATALOGO.motores.map((motor) => [motor.id, { HOME: casa, CODEX_HOME: path.join(casa, 'codex') }])),
  codex: { binario: process.execPath },
});
// Como em produção: o gestor chama a esteira quando um turno termina, e ela nasce logo depois dele.
const fila: { esteira: Esteira | null } = { esteira: null };
const turnos = new GestorDeTurnos({
  banco,
  barramento,
  motor: comAcesso(criarMotorSimulado({ atrasoMs: 10 }), (motor, acesso) => acessos.ajusteDoTurno(motor, acesso)),
  limite: 4,
  pastaDosBots: pasta,
  aoLiberar: () => fila.esteira?.despachar(),
  aprovacoes: { ganchos, aprovacoes, comando: 'o motor simulado não executa o gancho', porta: (servidorDoGancho.address() as AddressInfo).port },
});
const esteira = new Esteira({ banco, turnos, barramento, raiz: pasta });
fila.esteira = esteira;
const app = criarApp({ versao: '9.9.9-teste', banco, barramento, turnos, esteira, agenda: { agora: Date.now, reprogramar: () => undefined }, aprovacoes, limitador: new LimitadorDeTentativas(), acessos, intervaloPingMs: 50 });

const buscar: Buscar = (url, pedido) => fetch(url, pedido);
const buscarFluxo: BuscarFluxo = (url, pedido) => fetch(url, pedido) as unknown as ReturnType<BuscarFluxo>;

let servidor: Server;
let base = '';
let sessao: Sessao | null = null;
let api: Api;
let fluxo: FluxoEventos | undefined;
const eventos: Evento[] = [];
const sessoesRecusadas: Sessao[] = [];
let fluxoRecusado = false;

async function esperar(condicao: () => boolean, limiteMs = 5000): Promise<void> {
  const fim = Date.now() + limiteMs;
  while (!condicao() && Date.now() < fim) await new Promise((ok) => setTimeout(ok, 10));
  expect(condicao()).toBe(true);
}
const doTipo = <T extends Evento['tipo']>(tipo: T) => eventos.filter((e): e is Extract<Evento, { tipo: T }> => e.tipo === tipo);

beforeAll(async () => {
  servidor = serve({ fetch: app.fetch, hostname: '127.0.0.1', port: 0 }) as Server;
  await new Promise<void>((pronto) => servidor.once('listening', () => pronto()));
  base = `http://127.0.0.1:${(servidor.address() as AddressInfo).port}`;
  api = criarApi({
    buscar,
    sessaoAtual: () => sessao,
    aoNaoAutenticado: (recusada) => {
      sessoesRecusadas.push(recusada);
    },
  });
});

afterAll(async () => {
  fluxo?.parar();
  servidorDoGancho.closeAllConnections();
  servidorDoGancho.close();
  servidor.closeAllConnections();
  await new Promise<void>((fim) => servidor.close(() => fim()));
  rmSync(pasta, { recursive: true, force: true });
});

describe('cliente do app contra o servidor', () => {
  it('pareia, cria e edita um bot', async () => {
    const pareado = await api.parear(base, { codigo: criarCodigo(banco), nome: 'App de teste' });
    sessao = { servidor: base, token: pareado.token, dispositivo: pareado.dispositivo };

    fluxo = iniciarFluxoEventos({
      buscar: buscarFluxo,
      url: `${base}/v1/eventos`,
      token: pareado.token,
      aoEvento: (evento) => eventos.push(evento),
      aoNaoAutenticado: () => {
        fluxoRecusado = true;
      },
    });
    // Conexão aberta sem ponto de retomada: o app pede uma carga inicial a si mesmo.
    await esperar(() => doTipo('ressincronizar').length === 1);

    // O formulário monta as listas com o catálogo e cria o bot com o que a pessoa escolheu nelas.
    const catalogo = await api.catalogo();
    const motor = catalogo.motores.find((item) => item.pronto)!;
    const bot = await api.criarBot({
      nome: 'Scout',
      instrucoes: 'Seja breve.',
      modelo: motor.modelos[0]!.id,
      motor: motor.id,
      esforco: motor.esforcos[0]!.id,
      // O celular não escolhe a cor; o bot vem com uma, como se o desktop o tivesse criado.
      cor: 'lavanda',
      acesso: null,
    });
    expect(bot).toMatchObject({ motor: 'claude-code', modelo: 'fable', esforco: 'low' });
    // O Codex, pronto, entra na lista de motores do formulário, com os modelos e esforços dele.
    expect(motoresParaCriar(catalogo).map((opcao) => opcao.valor)).toEqual(['claude-code', 'codex']);
    expect(opcoesDeModelo(catalogo, 'codex').map((opcao) => opcao.valor)).toEqual(['', 'gpt-6.2-sol', 'gpt-6.2-astra', 'gpt-6.1-terra', 'gpt-6-luna']);
    const editado = await api.editarBot(bot.id, { nome: 'Scout 2', modelo: null, esforco: null });
    // A edição do celular não manda a cor, e ela continua a do bot.
    expect(editado).toMatchObject({ id: bot.id, nome: 'Scout 2', instrucoes: 'Seja breve.', motor: 'claude-code', modelo: null, esforco: null, cor: 'lavanda' });
    expect((await api.listarBots()).bots.map((b) => b.nome)).toEqual(['Scout 2']);
    await esperar(() => doTipo('bot_salvo').length === 2);
  });

  it('conversa com resposta aos poucos, pagina e para um turno', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    const turno = await api.enviarTurno(botId, { texto: 'olá mundo' });
    expect(turno.bot.estado).toBe('em_andamento');
    await esperar(() => doTipo('turno_terminado').length === 1);

    const trechos = doTipo('texto');
    let tamanho = 0;
    for (const trecho of trechos) {
      expect(trecho.posicao).toBe(tamanho);
      tamanho += trecho.trecho.length;
    }
    expect(trechos.map((t) => t.trecho).join('')).toBe('Você disse: olá mundo');

    const tudo = await api.listarMensagens(botId);
    expect(tudo.mensagens.map((m) => [m.seq, m.papel, m.estado])).toEqual([
      [1, 'usuario', 'completa'],
      [2, 'bot', 'completa'],
    ]);
    expect(await api.listarMensagens(botId, { limite: 1 })).toMatchObject({ temMais: true });
    expect((await api.listarMensagens(botId, { antes: 2, limite: 5 })).mensagens.map((m) => m.seq)).toEqual([1]);

    await api.enviarTurno(botId, { texto: Array.from({ length: 200 }, (_, i) => `p${i}`).join(' ') });
    await esperar(() => doTipo('texto').length > trechos.length);
    await api.pararTurno(botId);
    await esperar(() => doTipo('turno_terminado').some((e) => e.mensagem.estado === 'parada'));
    await expect(api.pararTurno(botId)).rejects.toThrow();
  });

  it('retoma o fluxo de onde parou, sem pedir tudo de novo', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    const salvosAntes = doTipo('bot_salvo').length;
    fluxo!.pausar();
    await api.editarBot(botId, { nome: 'Scout 3' });
    fluxo!.retomar();
    await esperar(() => doTipo('bot_salvo').length === salvosAntes + 1);
    expect(doTipo('bot_salvo').at(-1)?.bot.nome).toBe('Scout 3');
    expect(doTipo('ressincronizar')).toHaveLength(1);
  });

  it('recebe o pedido de aprovação e leva a decisão ao servidor', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    const terminadosAntes = doTipo('turno_terminado').length;
    await api.enviarTurno(botId, { texto: '!comando echo oi' });
    await esperar(() => doTipo('aprovacao_pedida').length === 1);

    const [pendente] = (await api.listarAprovacoes()).aprovacoes;
    expect(pendente).toMatchObject({ botId, ferramenta: 'Bash', resumo: 'echo oi', estado: 'pendente' });
    expect((await api.decidirAprovacao(pendente!.id, { decisao: 'aprovar' })).estado).toBe('aprovada');
    await esperar(() => doTipo('aprovacao_resolvida').length === 1 && doTipo('turno_terminado').length === terminadosAntes + 1);
    expect(doTipo('turno_terminado').at(-1)?.mensagem.texto).toBe('Comando permitido: echo oi');

    expect((await api.listarAprovacoes()).aprovacoes).toEqual([]);
    await expect(api.decidirAprovacao(pendente!.id, { decisao: 'negar' })).rejects.toThrow();
    await expect(api.decidirAprovacao('abcdefgh12345678', { decisao: 'aprovar' })).rejects.toThrow();
  });

  it('quem abre o app depois vê na conversa o pedido que já foi resolvido', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    // Um app recém-aberto: não viu o pedido nem a decisão passarem pelo fluxo de eventos.
    const armazem = criarArmazemDados();
    const operacoes = criarOperacoes(api, armazem);
    await Promise.all([operacoes.carregarAprovacoes(), operacoes.carregarConversa(botId)]);

    const estado = armazem.estado();
    const resolvidas = aprovacoesDoBot(estado.aprovacoes, botId);
    expect(resolvidas).toMatchObject([{ botId, ferramenta: 'Bash', resumo: 'echo oi', estado: 'aprovada' }]);
    // A linha do pedido fica logo depois da resposta em que ele surgiu (a lista vai da mais nova para a mais antiga).
    const itens = intercalarAprovacoes(mensagensVisiveis(estado.conversas[botId]!), resolvidas);
    const posicao = itens.findIndex((item) => ehAprovacao(item));
    expect(itens[posicao + 1]).toMatchObject({ id: resolvidas[0]!.mensagemId, texto: 'Comando permitido: echo oi' });
    expect(situacaoDoBot({ id: botId, turnoAtivo: false }, estado.aprovacoes)).toBeNull();
  });

  it('guarda e esquece o endereço de aviso push deste aparelho, e recusa um endereço fora do formato', async () => {
    const endereco = 'ExponentPushToken[contratocontratocontrato]';
    await api.registrarAviso({ endereco });
    expect(enderecosDeAviso(banco).map((destino) => destino.endereco)).toEqual([endereco]);
    await expect(api.registrarAviso({ endereco: 'https://outro.lugar/qualquer' })).rejects.toMatchObject({ codigo: 'dados_invalidos', status: 400 });
    expect(enderecosDeAviso(banco).map((destino) => destino.endereco)).toEqual([endereco]);
    await api.esquecerAviso();
    expect(enderecosDeAviso(banco)).toEqual([]);
  });

  it('o pedido que já esperava aparece mesmo se a primeira busca dos pendentes falha, sem ninguém pedir de novo', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    // O bot fica parado num pedido de aprovação antes de o app abrir: nenhum evento vai contar isso a ele.
    const pedidasAntes = doTipo('aprovacao_pedida').length;
    await api.enviarTurno(botId, { texto: '!comando echo esperando' });
    await esperar(() => doTipo('aprovacao_pedida').length === pedidasAntes + 1);

    // Um app recém-aberto, cuja primeira busca dos pendentes cai. O fluxo de eventos segue de pé.
    let quedas = 2;
    const comQueda: Buscar = (url, pedido) => {
      if (url.endsWith('/v1/aprovacoes') && quedas > 0) {
        quedas -= 1;
        return Promise.reject(new TypeError('rede fora'));
      }
      return fetch(url, pedido);
    };
    const armazem = criarArmazemDados();
    const operacoes = criarOperacoes(criarApi({ buscar: comQueda, sessaoAtual: () => sessao, aoNaoAutenticado: () => {} }), armazem);
    const recarga = criarRecarga({ carregar: operacoes.carregarAprovacoes, esperasMs: [5] });
    try {
      recarga.pedir();
      await esperar(() => armazem.estado().cargaDeAprovacoes === 'falhou');
      expect(aprovacoesDoBot(armazem.estado().aprovacoes, botId)).toEqual([]);

      await esperar(() => armazem.estado().cargaDeAprovacoes === 'pronta');
      expect(quedas).toBe(0);
      expect(aprovacoesDoBot(armazem.estado().aprovacoes, botId).filter((a) => a.estado === 'pendente')).toMatchObject([
        { botId, ferramenta: 'Bash', resumo: 'echo esperando', estado: 'pendente' },
      ]);
      expect(situacaoDoBot({ id: botId, turnoAtivo: true }, armazem.estado().aprovacoes)).not.toBeNull();
    } finally {
      recarga.parar();
      const pendente = (await api.listarAprovacoes()).aprovacoes[0];
      if (pendente) await api.decidirAprovacao(pendente.id, { decisao: 'negar' });
      await esperar(() => !turnos.ativo(botId));
    }
  });

  it('o envio que estoura o prazo não fica com a mensagem igual que outro aparelho mandou', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    const outro = await api.parear(base, { codigo: criarCodigo(banco), nome: 'Outro aparelho' });
    const doOutro = criarApi({
      buscar,
      sessaoAtual: () => ({ servidor: base, token: outro.token, dispositivo: outro.dispositivo }),
      aoNaoAutenticado: () => {},
    });
    // Este aparelho manda "ok", e o pedido estoura o prazo antes de chegar. Enquanto isso, o outro
    // manda o mesmo texto, e o dele chega.
    const armazem = criarArmazemDados();
    const operacoes = criarOperacoes(
      {
        ...api,
        enviarTurno: async () => {
          await doOutro.enviarTurno(botId, { texto: 'ok' });
          throw new ErroApi(CODIGOS_DO_APP.tempoEsgotado, null);
        },
      },
      armazem,
    );
    try {
      await expect(operacoes.enviar(botId, 'ok')).rejects.toMatchObject({ codigo: CODIGOS_DO_APP.envioSemConfirmacao });
      // A conversa foi buscada de novo e mostra a mensagem do outro: quem decide se manda de novo é a pessoa.
      const doUsuario = mensagensVisiveis(armazem.estado().conversas[botId]!).filter((m) => m.papel === 'usuario');
      expect(doUsuario[0]).toMatchObject({ texto: 'ok' });
    } finally {
      await esperar(() => !turnos.ativo(botId));
    }
  });

  it('quem tira a permissão de avisos não recebe mais aviso depois de reabrir o app', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    const endereco = 'ExponentPushToken[permissaopermissaoperm]';
    let permissao: Permissao = 'granted';
    const doAparelho: RecursosDoAviso = {
      projetoExpo: 'projeto-de-teste',
      ehAparelho: true,
      preparar: async () => {},
      permissao: async () => permissao,
      pedirPermissao: async () => permissao,
      obterEndereco: async () => endereco,
      registrar: (lido) => api.registrarAviso({ endereco: lido }),
      esquecer: () => api.esquecerAviso(),
    };
    // Um serviço de push de mentira, que só conta o que recebe para cada endereço.
    const recebidas: MensagemDeAviso[] = [];
    const aviso = new AvisoPush({
      banco,
      buscar: async (_url, pedido) => {
        const lote = JSON.parse(String(pedido.body)) as MensagemDeAviso[];
        recebidas.push(...lote);
        return Response.json({ data: lote.map((_, indice) => ({ status: 'ok', id: `recibo-${indice}` })) });
      },
    });
    const pedido = (id: string): Aprovacao => ({
      id,
      botId,
      mensagemId: 'mensagem00000001',
      ferramenta: 'Bash',
      resumo: 'echo oi',
      estado: 'pendente',
      criadaEm: 1,
      resolvidaEm: null,
      tarefaId: null,
    });
    const paraEsteAparelho = () => recebidas.filter((mensagem) => mensagem.to === endereco).length;

    // Com a permissão dada, o app deixa o endereço, e o pedido de aprovação vira aviso para ele.
    await expect(prepararAviso(doAparelho)).resolves.toBe('registrado');
    await aviso.avisarPedido(pedido('aprovacao0000001'));
    expect(paraEsteAparelho()).toBe(1);

    // A pessoa tira a permissão nos ajustes do sistema e reabre o app: o servidor esquece o endereço.
    permissao = 'denied';
    await expect(prepararAviso(doAparelho)).resolves.toBe('sem_permissao');
    await aviso.avisarPedido(pedido('aprovacao0000002'));
    expect(paraEsteAparelho()).toBe(1);
    expect(enderecosDeAviso(banco).map((destino) => destino.endereco)).not.toContain(endereco);
  });

  it('o formulário escolhe o acesso do bot, e a chave que ninguém guardou é recusada com a frase do app', async () => {
    const salvosAntes = doTipo('bot_salvo').length;
    const validar = (campos: Parameters<typeof validarBot>[0]) => {
      const lido = validarBot(campos);
      if (!lido.ok) throw new Error('o formulário recusou o que o teste montou');
      return lido.entrada;
    };

    // A assinatura escolhida na lista vai ao servidor e volta na resposta, na lista e no evento.
    const bot = await api.criarBot(validar({ ...CAMPOS_BOT_VAZIOS, nome: 'Com acesso', acesso: 'assinatura' }));
    expect(bot.acesso).toBe('assinatura');
    expect(camposDoBot(bot).acesso).toBe('assinatura');
    // O formulário reaberto e salvo sem mexer não tem o que mandar.
    expect(edicaoDoBot(bot, validar(camposDoBot(bot)))).toBeNull();
    await esperar(() => doTipo('bot_salvo').length === salvosAntes + 1);
    expect(doTipo('bot_salvo').at(-1)!.bot.acesso).toBe('assinatura');

    // Sem chave guardada para o motor, a chave é recusada na criação e na edição, e o bot fica como estava.
    const semChave = await api.criarBot(validar({ ...CAMPOS_BOT_VAZIOS, nome: 'Pela chave', acesso: 'chave' })).catch((erro: unknown) => erro);
    expect(temCodigo(semChave, 'sem_chave')).toBe(true);
    expect(mensagemDeErro(semChave)).toContain('chave de API guardada');
    const paraAChave = edicaoDoBot(bot, validar({ ...camposDoBot(bot), acesso: 'chave' }))!;
    expect(paraAChave).toEqual({ acesso: 'chave' });
    await expect(api.editarBot(bot.id, paraAChave)).rejects.toSatisfy((erro) => temCodigo(erro, 'sem_chave'));
    expect((await api.listarBots()).bots.find((item) => item.id === bot.id)!.acesso).toBe('assinatura');

    // Com a chave do motor guardada, o bot passa a rodar por ela, e o turno dele termina.
    expect(await acessos.guardarChave(bot.motor, 'chave-de-teste-0001')).toMatchObject({ chaveGuardada: true });
    expect((await api.editarBot(bot.id, paraAChave)).acesso).toBe('chave');
    const turno = await api.enviarTurno(bot.id, { texto: 'oi' });
    await esperar(() => doTipo('turno_terminado').some((fim) => fim.mensagem.id === turno.bot.id));
    expect(doTipo('turno_terminado').find((fim) => fim.mensagem.id === turno.bot.id)!.mensagem.estado).toBe('completa');

    // "Padrão do motor" vai como nulo e devolve o bot ao acesso do motor.
    const atual = (await api.listarBots()).bots.find((item) => item.id === bot.id)!;
    const deVolta = edicaoDoBot(atual, validar({ ...camposDoBot(atual), acesso: '' }))!;
    expect(deVolta).toEqual({ acesso: null });
    expect((await api.editarBot(bot.id, deVolta)).acesso).toBeNull();
    // A resposta do turno e a chave nunca aparecem em evento nenhum.
    expect(JSON.stringify(eventos)).not.toContain('chave-de-teste-0001');
  });

  it('uma tarefa da esteira, vista pelo app que ainda não tem quadro', async () => {
    const botId = (await api.listarBots()).bots[0]!.id;
    // O app não tem rota de ambiente nem de tarefa: quem as cria aqui é outro cliente, com o mesmo token.
    const direto = async (metodo: string, caminho: string, corpo?: unknown): Promise<{ status: number; corpo: unknown }> => {
      const resposta = await fetch(`${base}${caminho}`, {
        method: metodo,
        headers: { authorization: `Bearer ${sessao!.token}`, 'content-type': 'application/json' },
        ...(corpo === undefined ? {} : { body: JSON.stringify(corpo) }),
      });
      return { status: resposta.status, corpo: resposta.status === 204 ? null : await resposta.json() };
    };
    const criarTarefa = async (ambienteId: string, entrada: { titulo: string; descricao?: string }) => {
      const criada = await direto('POST', `/v1/ambientes/${ambienteId}/tarefas`, { botId, ...entrada });
      expect(criada.status).toBe(201);
      return EsquemaTarefa.parse(criada.corpo);
    };
    const lerTarefa = async (id: string) => EsquemaTarefa.parse((await direto('GET', `/v1/tarefas/${id}`)).corpo);

    // Um app aberto na conversa do bot: a lista de bots, os pendentes e a página da conversa, e daí
    // em diante só o que o fluxo de eventos traz.
    const armazem = criarArmazemDados();
    const operacoes = criarOperacoes(api, armazem);
    await Promise.all([operacoes.carregarBots(), operacoes.carregarAprovacoes(), operacoes.carregarPendencias(), operacoes.carregarConversa(botId)]);
    // "Precisa de você", como o app a mostra e como a rota a dá, na mesma forma: o tipo e o id.
    const naTela = (estado = armazem.estado()) =>
      linhasDePendencias(estado.pendencias, estado.aprovacoes, estado.bots).map((linha) => [linha.chave, linha.botDaConversa]);
    const naRota = async () =>
      (await api.listarPendencias()).pendencias.map((p) => [
        p.tipo === 'aprovacao' ? `aprovacao:${p.aprovacaoId}` : p.tipo === 'esteira_parada' ? 'esteira_parada' : `${p.tipo}:${p.tarefaId}`,
        p.tipo === 'aprovacao' ? p.botId : null,
      ]);
    expect(armazem.estado().pendencias.carga).toBe('pronta');
    expect(naTela()).toEqual([]);
    expect(await naRota()).toEqual([]);
    let lidos = eventos.length;
    const inicio = lidos;
    const receber = () => {
      for (; lidos < eventos.length; lidos += 1) armazem.despachar({ tipo: 'evento', evento: eventos[lidos]! });
    };
    const desde = <T extends Evento['tipo']>(tipo: T) =>
      eventos.slice(inicio).filter((e): e is Extract<Evento, { tipo: T }> => e.tipo === tipo);
    const botNoApp = () => armazem.estado().bots!.find((bot) => bot.id === botId)!;
    const conversaAntes = armazem.estado().conversas[botId]!;
    const paginaAntes = await api.listarMensagens(botId);
    expect(botNoApp().turnoAtivo).toBe(false);

    const ambiente = await direto('POST', '/v1/ambientes', { nome: 'Convivência' });
    expect(ambiente.status).toBe(201);
    const ambienteId = EsquemaAmbiente.parse(ambiente.corpo).id;
    const tarefa = await criarTarefa(ambienteId, { titulo: '!comando echo esteira' });
    const movida = await direto('POST', `/v1/tarefas/${tarefa.id}/mover`, { para: 'pronta' });
    expect(EsquemaTarefa.parse(movida.corpo).coluna).toBe('rodando');

    // O turno da tarefa para no pedido de aprovação. O app sabe que o bot está ocupado pelo `bot_salvo`.
    await esperar(() => desde('aprovacao_pedida').length === 1);
    receber();
    expect(botNoApp()).toMatchObject({ turnoAtivo: true, tarefaAtiva: tarefa.id });
    expect(desde('turno_iniciado')).toEqual([]);
    expect(desde('tarefa_turno_iniciado')).toMatchObject([{ tarefaId: tarefa.id, botId }]);
    // Os eventos da tarefa não mexem na conversa aberta do bot: é o mesmo estado de antes.
    expect(armazem.estado().conversas[botId]).toBe(conversaAntes);

    // O pedido da tarefa chega pelo evento, está na lista de pendentes e vira cartão no fim da conversa do bot.
    const pedido = desde('aprovacao_pedida')[0]!.aprovacao;
    expect(pedido).toMatchObject({ botId, tarefaId: tarefa.id, ferramenta: 'Bash', resumo: 'echo esteira', estado: 'pendente' });
    expect((await api.listarAprovacoes()).aprovacoes).toEqual([pedido]);
    const pendentes = aprovacoesDoBot(armazem.estado().aprovacoes, botId).filter((a) => a.estado === 'pendente');
    expect(pendentes).toEqual([pedido]);
    expect(situacaoDoBot(botNoApp(), armazem.estado().aprovacoes)).toBe('aguardando_aprovacao');
    const comCartao = intercalarAprovacoes(mensagensVisiveis(armazem.estado().conversas[botId]!), aprovacoesDoBot(armazem.estado().aprovacoes, botId));
    // A lista vai da mais nova para a mais antiga: o primeiro item é o fim da conversa.
    expect(comCartao[0]).toEqual(pedido);
    expect(comCartao.filter((item) => ehAprovacao(item) && item.estado === 'pendente')).toHaveLength(1);
    // O pedido que chega com o app aberto entra na lista na hora, e o toque leva à conversa do bot, onde está o cartão.
    expect(naTela()).toEqual([[`aprovacao:${pedido.id}`, botId]]);
    expect(await naRota()).toEqual(naTela());
    // A resposta da tarefa não é mensagem da conversa do bot.
    expect(paginaAntes.mensagens.map((m) => m.id)).not.toContain(pedido.mensagemId);
    expect(await api.listarMensagens(botId)).toEqual(paginaAntes);

    // A decisão vai pelo caminho de sempre, e a tarefa segue até o fim.
    await expect(operacoes.decidirAprovacao(pedido.id, 'aprovar')).resolves.toBe('decidida');
    await esperar(() => desde('tarefa_turno_terminado').length === 1 && desde('bot_salvo').some((e) => e.bot.id === botId && !e.bot.turnoAtivo));
    receber();
    expect(desde('tarefa_turno_terminado')[0]).toMatchObject({ tarefaId: tarefa.id, mensagem: { id: pedido.mensagemId, estado: 'completa', texto: 'Comando permitido: echo esteira' } });
    const concluida = await lerTarefa(tarefa.id);
    expect(concluida).toMatchObject({ coluna: 'concluida', desfecho: 'completa' });
    // A conta da tentativa: o que o motor informou e a duração, que aqui é a do relógio de verdade e
    // cobre a espera pela aprovação.
    expect(concluida.gasto).toMatchObject(USO_SIMULADO);
    expect(concluida.gasto.duracaoMs).toBeGreaterThan(0);
    expect(Number.isInteger(concluida.gasto.duracaoMs)).toBe(true);
    expect(botNoApp()).toMatchObject({ turnoAtivo: false, tarefaAtiva: null });
    expect(situacaoDoBot(botNoApp(), armazem.estado().aprovacoes)).toBeNull();
    expect(desde('turno_terminado')).toEqual([]);
    // Resolvido, o cartão some da conversa do bot sem deixar linha: a mensagem dele não está ali.
    expect(armazem.estado().conversas[botId]).toBe(conversaAntes);
    expect(precisaRecarregar(armazem.estado().conversas[botId]!)).toBe(false);
    const semCartao = intercalarAprovacoes(mensagensVisiveis(armazem.estado().conversas[botId]!), aprovacoesDoBot(armazem.estado().aprovacoes, botId));
    expect(semCartao.some((item) => ehAprovacao(item) && item.id === pedido.id)).toBe(false);
    // A página da conversa continua sem as mensagens e sem o pedido da tarefa.
    const paginaDepois = await api.listarMensagens(botId);
    expect(paginaDepois).toEqual(paginaAntes);
    expect((paginaDepois.aprovacoes ?? []).map((a) => a.id)).not.toContain(pedido.id);
    // As duas mensagens da tentativa estão na página da tarefa.
    const daTarefa = EsquemaListaMensagens.parse((await direto('GET', `/v1/tarefas/${tarefa.id}/mensagens`)).corpo);
    expect(daTarefa.mensagens.map((m) => [m.papel, m.tarefaId])).toEqual([
      ['usuario', tarefa.id],
      ['bot', tarefa.id],
    ]);

    // Uma segunda tarefa, longa: o "Parar" do app de hoje, que é o do bot, para a tarefa.
    const longa = await criarTarefa(ambienteId, { titulo: 'Tarefa longa', descricao: Array.from({ length: 200 }, (_, i) => `p${i}`).join(' ') });
    await direto('POST', `/v1/tarefas/${longa.id}/mover`, { para: 'pronta' });
    await esperar(() => desde('tarefa_texto').some((e) => e.tarefaId === longa.id));
    receber();
    expect(botNoApp()).toMatchObject({ turnoAtivo: true, tarefaAtiva: longa.id });
    // Com o bot ocupado pela tarefa, a mensagem da conversa é recusada como num turno em andamento.
    await expect(operacoes.enviar(botId, 'oi')).rejects.toSatisfy((erro) => temCodigo(erro, 'turno_em_andamento'));
    await operacoes.parar(botId);
    await esperar(() => desde('tarefa_turno_terminado').length === 2 && !turnos.ativo(botId));
    receber();
    expect(desde('tarefa_turno_terminado')[1]).toMatchObject({ tarefaId: longa.id, mensagem: { estado: 'parada' } });
    expect(await lerTarefa(longa.id)).toMatchObject({ coluna: 'falhou', desfecho: 'parada' });
    await esperar(() => {
      receber();
      return !botNoApp().turnoAtivo;
    });
    expect(armazem.estado().conversas[botId]).toBe(conversaAntes);
    expect(await api.listarMensagens(botId)).toEqual(paginaAntes);
    // A tarefa parada caiu em Falhou: entra na lista pelo `tarefa_salva`, sem levar a lugar nenhum no
    // celular, e o pedido decidido saiu. Um app recém-aberto vê o mesmo pela rota.
    expect(naTela()).toEqual([[`falhou:${longa.id}`, null]]);
    expect(await naRota()).toEqual(naTela());
    const recemAberto = criarArmazemDados();
    const operacoesDoRecemAberto = criarOperacoes(api, recemAberto);
    await Promise.all([operacoesDoRecemAberto.carregarBots(), operacoesDoRecemAberto.carregarAprovacoes(), operacoesDoRecemAberto.carregarPendencias()]);
    expect(naTela(recemAberto.estado())).toEqual(naTela());
    // Nada da esteira fica pendente para os casos seguintes.
    expect((await api.listarAprovacoes()).aprovacoes).toEqual([]);
    expect(EsquemaEsteira.parse((await direto('GET', '/v1/esteira')).corpo)).toEqual({ andando: true });
  });

  it('desparear revoga o token: a API e o fluxo passam a ser recusados', async () => {
    const atual = sessao!;
    await api.revogarDispositivo({ servidor: atual.servidor, token: atual.token });
    await expect(api.listarBots()).rejects.toThrow();
    expect(sessoesRecusadas).toEqual([atual]);
    await esperar(() => fluxoRecusado, 8000);
  });
});
