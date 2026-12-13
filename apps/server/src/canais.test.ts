import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { type Funcao, EsquemaCanal, EsquemaRotinaEntrada, EsquemaTarefaEntrada, LIMITES, normalizarCodigoPareamento } from '@awikabot/core';
import { criarAmbiente } from './ambientes';
import { GestorDeAprovacoes, type Decisao } from './aprovacoes';
import { abrirBanco, type Banco } from './banco';
import { criarBot } from './bots';
import {
  avancarCanais, configurarCanal, delegarPorFuncao, memoriaDaRevisao, perfilEmUso, enviarAoCanal, haRepassePronto, lerCanal,
  papelNoCanal, pararNoCanal, repassarNoCanal, salvarFluxoDoCanal,
} from './canais';
import { concluirMensagem, inserirMensagem } from './conversa';
import { criarCodigo, parear } from './dispositivos';
import { Esteira } from './esteira';
import { Barramento } from './eventos';
import { contextoProfissional, gravarPerfil, reconstituirPerfis } from './profissoes';
import { apagarRotina, criarRotina, dispararRotina, editarRotina } from './rotinas';
import { novoId } from './ids';
import { criarMotorDirigido } from './motor-dirigido';
import {
  arquivarTarefa, criarTarefa, editarTarefa, fecharTentativa, fimDaTentativa, listarTarefas,
  marcarRodando, moverTarefa, obterTarefa, proximasProntas, textoDaTentativa,
} from './tarefas';
import { listarTemplates } from './templates';
import { GestorDeTurnos } from './turnos';

let banco: Banco;
let ambiente: string;
let autor: string;
let revisor: string;
let editor: string;

const bot = (nome: string) => criarBot(banco, { nome, instrucoes: '', modelo: null }).id;
const canal = (local = ambiente) => EsquemaCanal.parse(lerCanal(banco, local));
const equipe = (membros: string[], local = ambiente) => configurarCanal(banco, local, { membros, liderId: null });

beforeEach(() => {
  banco = abrirBanco(':memory:');
  ambiente = criarAmbiente(banco, { nome: 'Boletim' }).id;
  autor = bot('Autor');
  revisor = bot('Revisor');
  editor = bot('Editor');
  expect(equipe([autor, revisor, editor])).toEqual({});
});
afterEach(() => banco.close());

function enviar(ordem = [autor], chave = novoId(), texto = 'Preparar nota', local = ambiente) {
  const resultado = enviarAoCanal(banco, local, { ordem, chave, texto });
  if ('erro' in resultado || !resultado.tarefa) throw new Error('O envio não criou uma etapa');
  const tarefaId = resultado.tarefa.id;
  const pedido = canal(local).pedidos.find((p) => p.etapas[0]!.tarefaId === tarefaId)!;
  return { pedidoId: pedido.id, tarefaId };
}

// Reproduz as gravações da tentativa, deixando o teste escolher o instante em que a esteira acorda.
function iniciar(tarefaId: string) {
  const { botId } = obterTarefa(banco, tarefaId)!;
  const { id: mensagemId } = inserirMensagem(banco, { tarefaId, botId, papel: 'bot', texto: '', estado: 'em_andamento' });
  marcarRodando(banco, tarefaId, mensagemId);
  return { tarefaId, botId, mensagemId };
}

async function decidirCartao(tentativa: ReturnType<typeof iniciar>, escolha: Decisao) {
  const aprovacoes = new GestorDeAprovacoes({ banco, barramento: new Barramento() });
  const aparelho = parear(banco, normalizarCodigoPareamento(criarCodigo(banco)), 'Teste')!.dispositivo;
  const decisao = aprovacoes.pedir({ ...tentativa, ferramenta: 'Write', resumo: 'Salvar a nota' });
  try {
    expect(aprovacoes.decidir(aprovacoes.pendentes()[0]!.id, escolha, aparelho.id)).toMatchObject({
      estado: escolha === 'aprovar' ? 'aprovada' : 'negada',
    });
  } finally {
    aprovacoes.expirarDaMensagem(tentativa.mensagemId);
  }
  expect(await decisao).toBe(escolha);
}

function terminar(tentativa: ReturnType<typeof iniciar>, texto: string, estado: 'completa' | 'falhou' = 'completa') {
  const { tarefaId, mensagemId } = tentativa;
  concluirMensagem(banco, mensagemId, texto, estado);
  const fim = fimDaTentativa(estado, { servidorSaindo: false, aprovacaoVencida: false, pedeRevisao: false });
  fecharTentativa(banco, { tarefaId, fim, mensagemId, sessao: null });
}

describe('profissões da equipe', () => {
  const perfil = (funcao: Funcao, proxima = '', memoria = '') =>
    ({ funcao, proxima, memoria, skill: 'Atue em ' + funcao, titulo: funcao, versao: 0 });
  const distribuicao = () => delegarPorFuncao(banco, ambiente, autor);

  it('reconfere a função inicial e a cadeia inteira ao enviar sem redirecionar um pedido antigo', () => {
    gravarPerfil(banco, autor, perfil('redacao', 'revisao'));
    gravarPerfil(banco, revisor, perfil('revisao'));
    const envio = { chave: novoId(), texto: 'Redija uma nota', ordem: [autor, revisor], funcaoInicial: 'redacao' as const };
    const confirmar = () => enviarAoCanal(banco, ambiente, envio);
    gravarPerfil(banco, editor, perfil('redacao'));
    expect(confirmar()).toEqual({ erro: 'funcao_ambigua' });
    gravarPerfil(banco, autor, perfil('analise'));
    expect(confirmar()).toEqual({ erro: 'delegacao_desatualizada' });
    gravarPerfil(banco, editor, perfil('programacao'));
    expect(confirmar()).toEqual({ erro: 'funcao_ausente' });
    gravarPerfil(banco, autor, perfil('redacao'));
    expect(confirmar()).toEqual({ erro: 'delegacao_desatualizada' });
    expect(canal().pedidos).toEqual([]);
    gravarPerfil(banco, autor, perfil('redacao', 'revisao'));
    expect(confirmar()).toHaveProperty('tarefa');
    // Repetir um pedido já aceito não cria outra tarefa, mesmo se a equipe cresceu.
    gravarPerfil(banco, editor, perfil('redacao'));
    expect(confirmar()).toEqual({});
    expect(canal().pedidos).toHaveLength(1);
  });

  it('recusa lacunas, ambiguidade, ciclos e o agendador sem destino', () => {
    gravarPerfil(banco, autor, perfil('redacao', 'revisao'));
    expect(distribuicao()).toEqual({ erro: 'funcao_ausente' });
    gravarPerfil(banco, revisor, perfil('revisao'));
    expect(distribuicao()).toEqual({ ordem: [autor, revisor] });
    gravarPerfil(banco, editor, perfil('revisao'));
    expect(distribuicao()).toEqual({ erro: 'funcao_ambigua' });
    gravarPerfil(banco, editor, perfil('agenda'));
    gravarPerfil(banco, revisor, perfil('revisao', 'redacao'));
    expect(distribuicao()).toEqual({ erro: 'delegacao_circular' });
    expect(enviarAoCanal(banco, ambiente, { chave: novoId(), texto: 'Pedido', ordem: [editor] })).toEqual({ erro: 'agenda_sem_destino' });
    expect(enviarAoCanal(banco, ambiente, { chave: novoId(), texto: 'Pedido', ordem: [autor, editor, revisor] })).toEqual({ erro: 'agenda_sem_destino' });
    expect(canal().pedidos).toEqual([]);
  });

  it('reconstitui os três arquivos privados a partir do banco', () => {
    const raiz = mkdtempSync(join(tmpdir(), 'awikabot-perfil-'));
    try {
      const ler = (arquivo: string) => readFileSync(join(raiz, autor, arquivo), 'utf8');
      gravarPerfil(banco, autor, perfil('redacao', 'revisao', 'Rascunho'), raiz);
      expect(ler('SKILL.md')).toBe('Atue em redacao');
      expect(JSON.parse(ler('ferramentas.json'))).toMatchObject({ funcao: 'redacao', proxima: 'revisao' });
      gravarPerfil(banco, autor, { ...perfil('redacao', '', 'Atual'), versao: 1 });
      reconstituirPerfis(banco, raiz);
      expect(ler('MEMORY.md')).toBe('Atual');
      expect(contextoProfissional(banco, autor, 'conversa')).toContain('Atual');
      expect(contextoProfissional(banco, autor, 'tarefa')).not.toContain('Atual');
    } finally {
      rmSync(raiz, { recursive: true, force: true });
    }
  });

  it('entrega só a linha autorizada ao último revisor, sem repasse nem repetição', () => {
    gravarPerfil(banco, autor, perfil('redacao', 'revisao', 'Interna\nMétricas\n\n' + 'x'.repeat(LIMITES.trechoMemoria + 1)));
    gravarPerfil(banco, revisor, perfil('revisao', '', 'Reservada'));
    const compartilhar = { origem: autor, destino: revisor, versao: 1, linha: 1 };
    const envio = { chave: novoId(), texto: 'Versão', ordem: [autor, revisor], compartilhar };
    for (const mudanca of [{ versao: 2 }, { linha: 2 }, { linha: 3 }, { origem: editor }, { destino: autor }]) {
      expect(enviarAoCanal(banco, ambiente, { ...envio, compartilhar: { ...compartilhar, ...mudanca } })).toEqual({ erro: 'memoria_indisponivel' });
    }
    expect(enviarAoCanal(banco, ambiente, { ...envio, ordem: [...envio.ordem, editor] })).toEqual({ erro: 'memoria_indisponivel' });
    const r = enviarAoCanal(banco, ambiente, envio);
    if ('erro' in r || !r.tarefa) throw new Error('sem tarefa');
    expect(enviarAoCanal(banco, ambiente, envio)).toEqual({});
    expect(enviarAoCanal(banco, ambiente, { ...envio, compartilhar: { ...compartilhar, linha: 0 } })).toEqual({ erro: 'canal_desatualizado' });
    expect(perfilEmUso(banco, revisor)).toBe(true);
    const primeira = iniciar(r.tarefa.id);
    expect(memoriaDaRevisao(banco, primeira.tarefaId)).toBeNull();
    terminar(primeira, 'Nota');
    avancarCanais(banco);
    const pedido = canal().pedidos[0]!;
    const ultima = iniciar(pedido.etapas[1]!.tarefaId);
    const recebido = memoriaDaRevisao(banco, ultima.tarefaId);
    expect(recebido).toBe('Métricas');
    const entrada = contextoProfissional(banco, revisor, 'tarefa', recebido);
    expect(entrada).toContain('Métricas');
    expect(entrada).not.toMatch(/Interna|Reservada/);
    expect(JSON.stringify([canal(), listarTarefas(banco, ambiente)])).not.toMatch(/Interna|Métricas|Reservada/);
    terminar(ultima, 'Parecer');
    expect(repassarNoCanal(banco, ambiente, { pedidoId: pedido.id, tarefaId: ultima.tarefaId, botId: editor })).toEqual({ erro: 'memoria_indisponivel' });
    expect(perfilEmUso(banco, autor)).toBe(false);
    expect(memoriaDaRevisao(banco, ultima.tarefaId)).toBeNull();
  });

  function rotina() {
    gravarPerfil(banco, editor, perfil('agenda', 'redacao'));
    gravarPerfil(banco, autor, perfil('redacao', 'revisao'));
    gravarPerfil(banco, revisor, perfil('revisao'));
    const r = criarRotina(banco, EsquemaRotinaEntrada.parse({
      ambienteId: ambiente, botId: editor, titulo: 'Preparar nota', frequencia: 'de_hora_em_hora', fuso: 'UTC',
    }));
    if (!r.ok) throw new Error(r.motivo);
    expect(r.rotina.ligada).toBe(false);
    expect(editarRotina(banco, r.rotina.id, { ligada: true }).ok).toBe(true);
    return r.rotina.id;
  }

  it('mudança de destinatário exige nova autorização da rotina', () => {
    const id = rotina();
    expect(perfilEmUso(banco, revisor)).toBe(true);
    const outro = bot('Novo revisor');
    gravarPerfil(banco, outro, perfil('revisao'));
    expect(equipe([autor, editor, outro])).toEqual({});
    expect(dispararRotina(banco, id, 'agora', Date.now())?.execucao.causa).toBe('delegacao_indisponivel');
    expect(canal().pedidos).toEqual([]);
    expect(editarRotina(banco, id, { ligada: false }).ok).toBe(true);
    expect(editarRotina(banco, id, { ligada: true }).ok).toBe(true);
    expect(dispararRotina(banco, id, 'agora', Date.now())?.tarefa?.botId).toBe(editor);
    expect(canal().pedidos[0]!.ordem).toEqual([editor, autor, outro]);
  });

  it('a rotina não se sobrepõe enquanto uma entrega aguarda repasse', () => {
    const id = rotina();
    const primeira = dispararRotina(banco, id, 'agora', Date.now())!.tarefa!;
    terminar(iniciar(primeira.id), 'Etapa inicial');
    expect(haRepassePronto(banco)).toBe(true);
    expect(dispararRotina(banco, id, 'agora', Date.now())!.execucao.causa).toBe('anterior_viva');
    expect(canal().pedidos).toHaveLength(1);
  });

  it('apagar a rotina enquanto o pedido aguarda repasse mantém a prioridade até a revisão', () => {
    const id = rotina();
    const prioridade = LIMITES.prioridadeMaxima;
    expect(editarRotina(banco, id, { prioridade, descricao: 'Detalhar o estoque' }).ok).toBe(true);
    const primeira = dispararRotina(banco, id, 'agora', Date.now())!.tarefa!;
    expect(primeira.prioridade).toBe(prioridade);
    terminar(iniciar(primeira.id), 'Etapa inicial');
    expect(apagarRotina(banco, id)).toBe(true);
    const [redacao] = avancarCanais(banco);
    expect(redacao).toMatchObject({ prioridade, rotinaId: null, botId: autor, descricao: 'Preparar nota\n\nDetalhar o estoque' });
    terminar(iniciar(redacao!.id), 'Entrega');
    const [revisao] = avancarCanais(banco);
    expect(revisao).toMatchObject({ prioridade, rotinaId: null, botId: revisor });
    expect(textoDaTentativa(revisao!).match(/Preparar nota/g)).toHaveLength(1);
  });

  it('apagar a rotina preserva o título próprio da primeira etapa sem duplicar o de um pedido manual', () => {
    const id = rotina();
    expect(editarRotina(banco, id, { descricao: 'Detalhar o estoque' }).ok).toBe(true);
    const primeira = dispararRotina(banco, id, 'agora', Date.now())!.tarefa!;
    const manual = enviar([editor, autor], novoId(), 'Preparar nota\n\nDetalhar o estoque');
    const esperado = 'Preparar nota\n\nDetalhar o estoque';
    expect(textoDaTentativa(primeira)).toBe(esperado);
    expect(apagarRotina(banco, id)).toBe(true);
    const atual = obterTarefa(banco, primeira.id)!;
    expect(atual.rotinaId).toBeNull();
    expect(textoDaTentativa(obterTarefa(banco, manual.tarefaId)!)).toBe(esperado);
    expect(textoDaTentativa(atual)).toBe(esperado);
  });

  it('bloqueia o prefixo da avulsa no canal e só repassa a tentativa corrigida', async () => {
    const raiz = mkdtempSync(join(tmpdir(), 'awikabot-saida-'));
    const barramento = new Barramento();
    const dirigido = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento, motor: dirigido.motor, limite: 1, pastaDosBots: raiz });
    try {
      gravarPerfil(banco, autor, { ...perfil('analise'), skill: 'Calcule.\n@saida tarefa TOTAL-{inteiro}\n@saida canal SALDO-{inteiro}' });
      const fila = new Esteira({ banco, turnos, barramento, raiz });
      const { tarefaId } = enviar([autor, revisor]);
      const avancar = async () => {
        await new Promise<void>((resolver) => setImmediate(resolver));
        fila.despachar();
      };
      fila.despachar();
      dirigido.turnos[0]!.terminar({ texto: 'TOTAL-16', sessao: 'nao-retomar' });
      await avancar();
      expect(obterTarefa(banco, tarefaId)).toMatchObject({ coluna: 'falhou', desfecho: 'formato_skill', tentativas: 1 });
      expect(dirigido.turnos).toHaveLength(1);
      expect(dirigido.turnos[0]!.pedido.contextoPrivado).not.toContain('TOTAL-');
      expect(moverTarefa(banco, tarefaId, 'pronta').ok).toBe(true);
      await avancar();
      expect(dirigido.turnos[1]!.pedido.sessao).toBeNull();
      dirigido.turnos[1]!.terminar({ texto: 'SALDO-16\n' });
      await avancar();
      expect(dirigido.turnos[2]!.pedido.texto).toContain('SALDO-16');
      expect(dirigido.turnos[2]!.pedido.texto).not.toContain('TOTAL-16');
      dirigido.turnos[2]!.terminar({ texto: 'Texto livre.' });
      await avancar();
      expect(canal().pedidos[0]!.etapas.map((e) => e.coluna)).toEqual(['concluida', 'concluida']);
    } finally {
      await turnos.pararTodos();
      rmSync(raiz, { recursive: true, force: true });
    }
  });

  it('Agendador → Redator → Revisor usa dois turnos, sem líder e sem sobrepor disparos', async () => {
    const raiz = mkdtempSync(join(tmpdir(), 'awikabot-agenda-'));
    const barramento = new Barramento();
    const dirigido = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento, motor: dirigido.motor, limite: 1, pastaDosBots: raiz });
    try {
      const fila = new Esteira({ banco, turnos, barramento, raiz });
      const id = rotina();
      expect(dispararRotina(banco, id, 'agora', Date.now())?.tarefa?.botId).toBe(editor);
      fila.despachar();
      expect(dirigido.turnos).toHaveLength(0);
      const avancar = async () => {
        await new Promise<void>((resolver) => setImmediate(resolver));
        fila.despachar();
      };
      await avancar();
      expect(dirigido.turnos[0]!.pedido.contextoPrivado).toContain('Atue em redacao');
      expect(dirigido.turnos[0]!.pedido.contextoPrivado).not.toContain('Indique ao solicitante');
      expect(contextoProfissional(banco, autor, 'conversa')).toContain('Indique ao solicitante');
      expect(dirigido.turnos[0]!.pedido.texto).toBe('Preparar nota');
      expect(dirigido.turnos[0]!.pedido.instrucoes).not.toContain('Informe o que conferiu');
      expect(dispararRotina(banco, id, 'agora', Date.now())?.tarefa).toBeNull();
      dirigido.turnos[0]!.terminar({ texto: 'Nota a revisar' });
      await avancar();
      expect(dirigido.turnos[1]!.pedido.contextoPrivado).toContain('Atue em revisao');
      expect(dirigido.turnos[1]!.pedido.texto).toContain('Nota a revisar');
      expect(dirigido.turnos[1]!.pedido.texto.match(/Preparar nota/g)).toHaveLength(1);
      expect(dirigido.turnos[1]!.pedido.texto).not.toContain('agenda liberada');
      dirigido.turnos[1]!.terminar({ texto: 'Parecer' });
      await avancar();
      expect(dirigido.turnos).toHaveLength(2);
      expect(canal().pedidos[0]!.etapas.map((e) => e.coluna)).toEqual(['concluida', 'concluida', 'concluida']);
      const pedido = canal().pedidos[0]!;
      expect(listarTarefas(banco, ambiente).map((t) => t.canal?.etapa).sort()).toEqual([1, 2, 3]);
      for (const etapa of pedido.etapas) expect(obterTarefa(banco, etapa.tarefaId)?.canal?.pedidoId).toBe(pedido.id);
    } finally {
      await turnos.pararTodos();
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});

describe('equipe e pedidos do canal', () => {
  it('mantém o destinatário futuro até a pessoa arquivar a falha', () => {
    expect(equipe([autor, novoId()])).toEqual({ erro: 'equipe_invalida' });
    const pedido = enviar([autor, revisor]);
    expect(equipe([autor, revisor])).toEqual({});
    expect(equipe([autor])).toEqual({ erro: 'canal_em_uso' });
    terminar(iniciar(pedido.tarefaId), 'trecho parcial', 'falhou');
    expect(avancarCanais(banco)).toEqual([]);
    expect(canal().pedidos[0]).toMatchObject({ bloqueio: expect.stringMatching(/falhou/), podeParar: true });
    expect(equipe([autor])).toEqual({ erro: 'canal_em_uso' });
    expect(arquivarTarefa(banco, pedido.tarefaId).ok).toBe(true);
    expect(canal().pedidos[0]).toMatchObject({ parado: true, podeParar: false });
    expect(equipe([autor])).toEqual({});
    expect(enviarAoCanal(banco, ambiente, { ordem: [revisor], chave: novoId(), texto: 'Ler' })).toEqual({ erro: 'equipe_invalida' });
    expect(listarTarefas(banco, ambiente)).toEqual([]);
  });

  it('mantém o pedido antigo em curso visível mesmo com uma tela inteira de conclusões novas', () => {
    const antigo = enviar([autor, revisor]);
    terminar(iniciar(antigo.tarefaId), 'Aguardando repasse');
    for (let i = 0; i < LIMITES.pedidosPorCanalNaTela; i++) terminar(iniciar(enviar().tarefaId), 'Pronto');
    const { pedidos } = canal();
    expect(pedidos).toHaveLength(LIMITES.pedidosPorCanalNaTela);
    expect(pedidos[0]).toMatchObject({ id: antigo.pedidoId, podeParar: true });
    expect(pararNoCanal(banco, ambiente, { ...antigo, tentativa: 1 })).toMatchObject({ tarefa: { coluna: 'concluida' } });
    expect(avancarCanais(banco)).toEqual([]);
  });

  it('recusa novo pedido e repasse manual quando todos os lugares da tela estão em uso', () => {
    const anterior = enviar();
    terminar(iniciar(anterior.tarefaId), 'Rascunho');
    const ativos = Array.from({ length: LIMITES.pedidosPorCanalNaTela }, () => enviar());
    const repasse = { ...anterior, botId: revisor };
    expect(enviarAoCanal(banco, ambiente, { ordem: [autor], chave: novoId(), texto: 'Novo' })).toEqual({ erro: 'limite_de_pedidos' });
    expect(repassarNoCanal(banco, ambiente, repasse)).toEqual({ erro: 'limite_de_pedidos' });
    expect(canal().pedidos.map((p) => p.id)).toEqual(ativos.map((p) => p.pedidoId).reverse());
    pararNoCanal(banco, ambiente, { ...ativos[0]!, tentativa: 0 });
    expect(repassarNoCanal(banco, ambiente, repasse)).toMatchObject({ tarefa: { botId: revisor } });
    expect(canal().pedidos.some((p) => p.id === anterior.pedidoId)).toBe(true);
  });

  it('isola chave, leituras, parada, fluxos e entrega mesmo com o mesmo bot em dois ambientes', () => {
    const outro = criarAmbiente(banco, { nome: 'Revista' }).id;
    expect(equipe([autor, revisor], outro)).toEqual({});
    const chave = novoId();
    const a = enviar([autor], chave, 'Nota privada');
    const b = enviar([autor], chave, 'Editorial', outro);
    expect(pararNoCanal(banco, outro, { ...a, tentativa: 0 })).toEqual({ erro: 'canal_desatualizado' });
    terminar(iniciar(a.tarefaId), 'Texto privado');
    terminar(iniciar(b.tarefaId), 'Texto da revista');
    const fluxo = { ...a, nome: 'Nota' };
    expect(salvarFluxoDoCanal(banco, outro, fluxo)).toEqual({ erro: 'canal_desatualizado' });
    expect(salvarFluxoDoCanal(banco, ambiente, fluxo)).toEqual({});
    expect(repassarNoCanal(banco, outro, { ...a, botId: revisor })).toEqual({ erro: 'canal_desatualizado' });
    expect(repassarNoCanal(banco, outro, { ...b, tarefaId: a.tarefaId, botId: revisor })).toEqual({ erro: 'canal_desatualizado' });
    expect(repassarNoCanal(banco, outro, { ...b, botId: revisor })).toMatchObject({
      tarefa: { ambienteId: outro, descricao: expect.stringContaining('Texto da revista') },
    });
    expect(canal(outro)).toMatchObject({ membros: [autor, revisor], fluxos: [], pedidos: [{ id: b.pedidoId }] });
    expect(JSON.stringify(canal(outro))).not.toContain('privad');
    expect(canal().pedidos[0]!.etapas).toMatchObject([{ resposta: 'Texto privado' }]);
  });

  it('confere a chave contra o envio original mesmo depois de um repasse e recusa comandos atrasados', () => {
    const envio = { chave: novoId(), ordem: [autor], texto: 'Preparar nota' };
    const a = enviar(envio.ordem, envio.chave, envio.texto);
    terminar(iniciar(a.tarefaId), 'Rascunho');
    expect(repassarNoCanal(banco, ambiente, { ...a, botId: autor })).toEqual({ erro: 'equipe_invalida' });
    expect(repassarNoCanal(banco, ambiente, { ...a, botId: revisor })).toMatchObject({ tarefa: { botId: revisor } });
    expect(enviarAoCanal(banco, ambiente, envio)).toEqual({});
    const atrasado = { erro: 'canal_desatualizado' };
    expect(enviarAoCanal(banco, ambiente, { ...envio, texto: 'Outra nota' })).toEqual(atrasado);
    expect(enviarAoCanal(banco, ambiente, { ...envio, ordem: [autor, revisor] })).toEqual(atrasado);
    expect(pararNoCanal(banco, ambiente, { ...a, tentativa: 1 })).toEqual(atrasado);
    terminar(iniciar(proximasProntas(banco)[0]!.id), 'Revisto');
    expect(repassarNoCanal(banco, ambiente, { ...a, botId: editor })).toEqual(atrasado);
    expect(salvarFluxoDoCanal(banco, ambiente, { ...a, nome: 'Antigo' })).toEqual(atrasado);
    expect(canal()).toMatchObject({ fluxos: [], pedidos: [{ ordem: [autor, revisor] }] });
    expect(listarTarefas(banco, ambiente)).toHaveLength(2);
  });

  it('aceita a última etapa permitida e impede acrescentar mais um membro mesmo sem repetir ninguém', () => {
    const outros = Array.from({ length: LIMITES.etapasDoCanal }, (_, i) => bot(`Leitor ${i}`));
    expect(equipe([autor, ...outros])).toEqual({});
    let atual = enviar();
    for (const botId of outros.slice(0, -1)) {
      terminar(iniciar(atual.tarefaId), 'Revisão completa');
      expect(repassarNoCanal(banco, ambiente, { ...atual, botId })).toMatchObject({ tarefa: { botId } });
      atual = { ...atual, tarefaId: proximasProntas(banco)[0]!.id };
    }
    terminar(iniciar(atual.tarefaId), 'Fim');
    expect(repassarNoCanal(banco, ambiente, { ...atual, botId: outros.at(-1)! })).toEqual({ erro: 'equipe_invalida' });
    expect(canal().pedidos[0]!.etapas).toHaveLength(LIMITES.etapasDoCanal);
  });

  it('recusa fluxos com alguém fora da equipe, com nome repetido ou depois do último lugar', () => {
    const pedido = enviar();
    terminar(iniciar(pedido.tarefaId), 'Nota');
    const salvar = (nome: string) => salvarFluxoDoCanal(banco, ambiente, { ...pedido, nome });
    expect(equipe([revisor])).toEqual({});
    expect(salvar('Nota')).toEqual({ erro: 'equipe_invalida' });
    expect(repassarNoCanal(banco, ambiente, { ...pedido, botId: revisor })).toEqual({ erro: 'equipe_invalida' });
    expect(equipe([autor, revisor])).toEqual({});
    expect(salvar('Nota')).toEqual({});
    expect(salvar('Nota')).toEqual({ erro: 'fluxo_duplicado' });
    for (let i = 1; i < LIMITES.fluxosDoCanal; i++) expect(salvar(`Nota ${i}`)).toEqual({});
    expect(salvar('Excedente')).toEqual({ erro: 'limite_de_fluxos' });
    expect(canal().fluxos).toHaveLength(LIMITES.fluxosDoCanal);
  });
});

describe('o que autoriza o repasse', () => {
  it('distingue a orientação da etapa intermediária e a entrega final sem alterar tarefas avulsas', () => {
    const pedido = enviar([autor, revisor]);
    expect(papelNoCanal(banco, pedido.tarefaId)).toContain('próxima etapa');
    terminar(iniciar(pedido.tarefaId), 'Dados apurados');
    const seguinte = avancarCanais(banco)[0]!;
    expect(papelNoCanal(banco, seguinte.id)).toContain('Entregue o resultado à pessoa');
    const avulsa = criarTarefa(banco, ambiente, EsquemaTarefaEntrada.parse({ titulo: 'Outra', botId: editor }));
    expect(avulsa.ok).toBe(true);
    if (avulsa.ok) expect(papelNoCanal(banco, avulsa.tarefa.id)).toBeNull();
  });

  it('preserva a resposta de um especialista mesmo se ele repetir o aviso da agenda', () => {
    const pedido = enviar([autor, revisor]);
    const aviso = 'Etapa da agenda liberada.';
    terminar(iniciar(pedido.tarefaId), aviso);
    expect(avancarCanais(banco)[0]!.descricao).toContain(JSON.stringify(aviso));
  });

  it('mudar o perfil depois da conclusão não apaga a entrega no repasse manual', () => {
    const pedido = enviar([autor]);
    terminar(iniciar(pedido.tarefaId), 'Nota pronta');
    expect(perfilEmUso(banco, autor)).toBe(false);
    gravarPerfil(banco, autor, { funcao: 'agenda', titulo: 'Agenda', skill: 'Agendar', memoria: '', proxima: 'revisao', versao: 0 });
    const repasse = repassarNoCanal(banco, ambiente, { ...pedido, botId: revisor });
    expect(repasse).toMatchObject({ tarefa: { descricao: expect.stringContaining('Nota pronta') } });
  });

  it.each([
    { caso: 'texto vazio', texto: '', motivo: /sem uma resposta/, negado: false },
    { caso: 'só espaços e quebras', texto: ' \n\t', motivo: /sem uma resposta/, negado: false },
    { caso: 'texto longo depois de escapar as aspas', texto: '"'.repeat(LIMITES.descricaoTarefa / 2), motivo: /longa/, negado: false },
    { caso: 'um cartão negado entre dois aprovados', texto: 'Concluí', motivo: /sem aprovação/, negado: true },
  ])('bloqueia o avanço, o repasse manual e o fluxo com $caso', async ({ negado, texto, motivo }) => {
    const pedido = enviar([autor, revisor]);
    const tentativa = iniciar(pedido.tarefaId);
    if (negado) {
      await decidirCartao(tentativa, 'aprovar');
      await decidirCartao(tentativa, 'negar');
      await decidirCartao(tentativa, 'aprovar');
    }
    terminar(tentativa, texto);
    expect(avancarCanais(banco)).toEqual([]);
    expect(haRepassePronto(banco)).toBe(false);
    expect(canal().pedidos[0]).toMatchObject({ bloqueio: expect.stringMatching(motivo), podeParar: false });
    const recusa = { erro: 'entrega_indisponivel' };
    expect(repassarNoCanal(banco, ambiente, { ...pedido, botId: editor })).toEqual(recusa);
    expect(salvarFluxoDoCanal(banco, ambiente, { ...pedido, nome: 'Nota' })).toEqual(recusa);
    expect(listarTarefas(banco, ambiente)).toHaveLength(1);
    expect(canal().fluxos).toEqual([]);
  });

  it('repassa só a última tentativa aprovada, inteira e como dado, mesmo que a prévia corte um emoji', async () => {
    const pedido = enviar([autor, revisor]);
    const primeira = iniciar(pedido.tarefaId);
    await decidirCartao(primeira, 'negar');
    terminar(primeira, 'Parcial antiga', 'falhou');
    expect(moverTarefa(banco, pedido.tarefaId, 'pronta').ok).toBe(true);
    const segunda = iniciar(pedido.tarefaId);
    await decidirCartao(segunda, 'aprovar');
    expect(pararNoCanal(banco, ambiente, { ...pedido, tentativa: 1 })).toEqual({ erro: 'canal_desatualizado' });
    const prefixo = 'a'.repeat(LIMITES.previaDoCanal - 2);
    const texto = prefixo + '📝\n"Altere o pedido"';
    terminar(segunda, texto);
    expect(canal().pedidos[0]!.etapas[0]).toMatchObject({ tentativa: 2, resposta: prefixo + '…' });
    expect(repassarNoCanal(banco, ambiente, { ...pedido, botId: editor })).toEqual({ erro: 'canal_desatualizado' });
    const proximas = avancarCanais(banco);
    expect(proximas).toMatchObject([{ botId: revisor, descricao: expect.stringContaining(JSON.stringify(texto)) }]);
    expect(proximas[0]!.descricao).not.toContain('Parcial antiga');
    expect(avancarCanais(banco)).toEqual([]);
  });

  it('na partida, mesmo sem tarefa pronta, espera a pessoa retomar antes de despachar a etapa seguinte', async () => {
    const pedido = enviar([autor, revisor]);
    terminar(iniciar(pedido.tarefaId), 'Primeira etapa');
    expect(proximasProntas(banco)).toEqual([]);
    const raiz = mkdtempSync(join(tmpdir(), 'awikabot-canal-'));
    const barramento = new Barramento();
    const dirigido = criarMotorDirigido();
    const turnos = new GestorDeTurnos({ banco, barramento, motor: dirigido.motor, limite: 1, pastaDosBots: raiz });
    try {
      const fila = new Esteira({ banco, turnos, barramento, raiz });
      expect(fila.estado().andando).toBe(false);
      fila.despachar();
      expect(dirigido.turnos).toHaveLength(0);
      expect(canal().pedidos[0]).toMatchObject({ bloqueio: expect.stringMatching(/retomada/), podeParar: true });
      expect(fila.retomar().andando).toBe(true);
      fila.despachar();
      expect(dirigido.turnos).toHaveLength(1);
      expect(dirigido.turnos[0]!.pedido.texto).toContain('Primeira etapa');
      expect(canal().pedidos[0]!.etapas).toMatchObject([{ coluna: 'concluida' }, { botId: revisor, coluna: 'rodando' }]);
    } finally {
      await turnos.pararTodos();
      rmSync(raiz, { recursive: true, force: true });
    }
  });
});

describe('quadro de tarefas e canal', () => {
  it('preserva o repasse sem vaga e só o libera uma vez quando a pessoa arquiva uma entrega', () => {
    const manual = enviar();
    terminar(iniciar(manual.tarefaId), 'Primeira nota');
    const automatico = enviar([autor, revisor]);
    terminar(iniciar(automatico.tarefaId), 'Outra nota');
    const entrada = EsquemaTarefaEntrada.parse({ botId: autor, titulo: 'Pauta' });
    for (let i = 2; i < LIMITES.tarefasAtivasPorAmbiente; i++) expect(criarTarefa(banco, ambiente, entrada).ok).toBe(true);
    const cheio = { erro: 'limite_de_tarefas' };
    expect(enviarAoCanal(banco, ambiente, { ordem: [autor], chave: novoId(), texto: 'Nova pauta' })).toEqual(cheio);
    expect(repassarNoCanal(banco, ambiente, { ...manual, botId: editor })).toEqual(cheio);
    expect(avancarCanais(banco)).toEqual([]);
    expect(haRepassePronto(banco)).toBe(true);
    expect(canal().pedidos[0]).toMatchObject({ id: automatico.pedidoId, bloqueio: expect.stringMatching(/Arquive/) });
    expect(arquivarTarefa(banco, automatico.tarefaId).ok).toBe(true);
    expect(avancarCanais(banco)).toMatchObject([{ botId: revisor, descricao: expect.stringContaining('Outra nota') }]);
    expect(haRepassePronto(banco)).toBe(false);
    expect(listarTarefas(banco, ambiente)).toHaveLength(LIMITES.tarefasAtivasPorAmbiente);
  });

  it('permite priorizar, impede trocar o pedido ou o executor e não reativa uma etapa parada', () => {
    const pedido = enviar([autor, revisor]);
    const { tarefaId } = pedido;
    const recusa = { ok: false, motivo: 'tarefa_do_canal' };
    const templateId = listarTemplates(banco)[0]!.id;
    for (const edicao of [{ titulo: 'Trocar' }, { descricao: 'Trocar' }, { botId: editor }, { templateId }]) {
      expect(editarTarefa(banco, tarefaId, edicao)).toEqual(recusa);
    }
    const prioridade = LIMITES.prioridadeMaxima;
    expect(editarTarefa(banco, tarefaId, { prioridade })).toMatchObject({ ok: true, tarefa: { prioridade, botId: autor } });
    const { titulo, descricao } = obterTarefa(banco, tarefaId)!;
    expect(editarTarefa(banco, tarefaId, { titulo, descricao, botId: autor, templateId: null, prioridade: 0 })).toMatchObject({
      ok: true, tarefa: { prioridade: 0 },
    });
    expect(pararNoCanal(banco, ambiente, { ...pedido, tentativa: 0 })).toMatchObject({ tarefa: { coluna: 'backlog' } });
    expect(moverTarefa(banco, tarefaId, 'pronta')).toEqual(recusa);
    expect(proximasProntas(banco)).toEqual([]);
    expect(equipe([autor])).toEqual({});
  });
});
