import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export type Banco = DatabaseSync;

/** Cada item é uma migração; a posição dela, mais um, é o `user_version` depois de aplicada. */
const MIGRACOES: string[] = [
  `
  CREATE TABLE dispositivos (
    id TEXT PRIMARY KEY,
    nome TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    criado_em INTEGER NOT NULL,
    visto_em INTEGER,
    revogado_em INTEGER
  ) STRICT;

  CREATE TABLE codigos_pareamento (
    codigo_hash TEXT PRIMARY KEY,
    expira_em INTEGER NOT NULL,
    usado_em INTEGER
  ) STRICT;

  CREATE TABLE bots (
    id TEXT PRIMARY KEY,
    nome TEXT NOT NULL,
    instrucoes TEXT NOT NULL,
    modelo TEXT,
    sessao_motor TEXT,
    criado_em INTEGER NOT NULL,
    atualizado_em INTEGER NOT NULL
  ) STRICT;

  CREATE TABLE mensagens (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL REFERENCES bots (id),
    seq INTEGER NOT NULL,
    papel TEXT NOT NULL CHECK (papel IN ('usuario', 'bot')),
    texto TEXT NOT NULL,
    estado TEXT NOT NULL CHECK (estado IN ('completa', 'em_andamento', 'parada', 'falhou')),
    criada_em INTEGER NOT NULL,
    UNIQUE (bot_id, seq)
  ) STRICT;
  `,
  `
  CREATE TABLE aprovacoes (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL REFERENCES bots (id),
    mensagem_id TEXT NOT NULL REFERENCES mensagens (id),
    ferramenta TEXT NOT NULL,
    resumo TEXT NOT NULL,
    estado TEXT NOT NULL CHECK (estado IN ('pendente', 'aprovada', 'negada', 'expirada')),
    criada_em INTEGER NOT NULL,
    resolvida_em INTEGER,
    resolvida_por TEXT REFERENCES dispositivos (id)
  ) STRICT;

  CREATE INDEX aprovacoes_pendentes ON aprovacoes (estado, criada_em);
  `,
  // O motor de cada bot, escolhido na criação, e o esforço. Bot de antes é do Claude Code, com o
  // esforço padrão: o mesmo que ele já rodava.
  `
  ALTER TABLE bots ADD COLUMN motor TEXT NOT NULL DEFAULT 'claude-code';
  ALTER TABLE bots ADD COLUMN esforco TEXT;
  `,
  // Cada página do histórico busca os pedidos resolvidos das mensagens dela. Sem este índice, a busca
  // percorre as aprovações de todas as conversas, com o servidor inteiro esperando.
  `
  CREATE INDEX aprovacoes_por_mensagem ON aprovacoes (mensagem_id);
  `,
  // O endereço de aviso push de cada aparelho, que o serviço da Expo entrega ao app. Sem ele,
  // o aparelho não recebe aviso com o app fechado.
  `
  ALTER TABLE dispositivos ADD COLUMN aviso_endereco TEXT;
  `,
  // A cor que a pessoa escolheu para o bot. Sem escolha, ou bot de antes, é a automática, que o
  // app tira do id do bot.
  `
  ALTER TABLE bots ADD COLUMN cor TEXT;
  `,
  // O acesso de cada bot: a assinatura ou a chave de API guardada para o motor dele. Bot de antes
  // fica sem escolha e segue o acesso do motor, que é como ele já rodava.
  `
  ALTER TABLE bots ADD COLUMN acesso TEXT CHECK (acesso IN ('assinatura', 'chave'));
  `,
  // Os templates: o papel de um bot numa tarefa. Nascem três, que a pessoa pode editar ou apagar.
  // O texto deles é o desta migração para sempre: mudar o que um banco novo recebe é outra migração.
  `
  CREATE TABLE templates (
    id TEXT PRIMARY KEY,
    nome TEXT NOT NULL,
    instrucoes TEXT NOT NULL,
    criado_em INTEGER NOT NULL,
    atualizado_em INTEGER NOT NULL
  ) STRICT;

  INSERT INTO templates (id, nome, instrucoes, criado_em, atualizado_em) VALUES
    (
      'tplprogramador01',
      'Programador',
      'Faça a tarefa na pasta de trabalho. Antes de mudar algo, leia o que já existe e siga o estilo do projeto. Mude só o que a tarefa pede. Ao terminar, rode os testes que houver e diga o que mudou, em quais arquivos, e o que não foi conferido.',
      unixepoch() * 1000,
      unixepoch() * 1000
    ),
    (
      'tplrevisor000001',
      'Revisor',
      'Revise a entrega da tarefa sem mudar nenhum arquivo. Leia o que mudou e confira contra o que a tarefa pede. Liste cada problema com o arquivo e o motivo, do mais grave ao menos grave. Se não achar problema, diga isso em uma linha.',
      unixepoch() * 1000 + 1,
      unixepoch() * 1000 + 1
    ),
    (
      'tplpesquisador01',
      'Pesquisador',
      'Levante o que a tarefa pergunta sem mudar nenhum arquivo. Diga de onde vem cada informação e separe o que foi conferido do que é suposição. Termine com uma recomendação curta.',
      unixepoch() * 1000 + 2,
      unixepoch() * 1000 + 2
    );
  `,
  // A esteira: o ambiente, que é uma pasta de trabalho; as tarefas dele; e cada passagem de coluna
  // de uma tarefa. A pasta não é coluna: sai do id do ambiente. Só tem `CHECK` o que é estável: a
  // coluna já aceita `revisao`, da etapa de revisão, e `desfecho` e `causa` são texto, porque o
  // vocabulário deles cresce e um `CHECK` só muda recriando a tabela. Os dois índices únicos são a
  // trava, no banco, de uma tarefa rodando por ambiente e uma por bot.
  `
  CREATE TABLE ambientes (
    id TEXT PRIMARY KEY,
    nome TEXT NOT NULL,
    criado_em INTEGER NOT NULL,
    atualizado_em INTEGER NOT NULL
  ) STRICT;

  CREATE TABLE tarefas (
    id TEXT PRIMARY KEY,
    ambiente_id TEXT NOT NULL REFERENCES ambientes (id),
    bot_id TEXT NOT NULL REFERENCES bots (id),
    template_id TEXT REFERENCES templates (id) ON DELETE SET NULL,
    titulo TEXT NOT NULL,
    descricao TEXT NOT NULL,
    prioridade INTEGER NOT NULL CHECK (prioridade >= 0),
    coluna TEXT NOT NULL CHECK (coluna IN ('backlog', 'pronta', 'rodando', 'revisao', 'falhou', 'concluida')),
    desfecho TEXT,
    tentativas INTEGER NOT NULL DEFAULT 0 CHECK (tentativas >= 0),
    sessao_motor TEXT,
    pronta_em INTEGER,
    arquivada_em INTEGER,
    criada_em INTEGER NOT NULL,
    atualizada_em INTEGER NOT NULL,
    CHECK (coluna <> 'pronta' OR pronta_em IS NOT NULL)
  ) STRICT;

  CREATE TABLE tarefa_passagens (
    id TEXT PRIMARY KEY,
    tarefa_id TEXT NOT NULL REFERENCES tarefas (id),
    seq INTEGER NOT NULL,
    de TEXT,
    para TEXT NOT NULL,
    causa TEXT NOT NULL,
    mensagem_id TEXT REFERENCES mensagens (id),
    criada_em INTEGER NOT NULL,
    UNIQUE (tarefa_id, seq)
  ) STRICT;

  CREATE INDEX tarefas_por_ambiente ON tarefas (ambiente_id, criada_em, id);
  CREATE INDEX tarefas_da_fila ON tarefas (prioridade DESC, pronta_em, id)
    WHERE coluna = 'pronta' AND arquivada_em IS NULL;
  CREATE UNIQUE INDEX tarefa_rodando_por_ambiente ON tarefas (ambiente_id) WHERE coluna = 'rodando';
  CREATE UNIQUE INDEX tarefa_rodando_por_bot ON tarefas (bot_id) WHERE coluna = 'rodando';
  `,
  // As mensagens e os pedidos de aprovação de uma tarefa moram nas tabelas de sempre, com o bot que
  // a executa e a ordem dele, e levam a tarefa: `NULL` é a conversa do bot. O índice é a página de
  // mensagens de uma tarefa, e só tem as linhas de tarefa.
  `
  ALTER TABLE mensagens ADD COLUMN tarefa_id TEXT REFERENCES tarefas (id);
  ALTER TABLE aprovacoes ADD COLUMN tarefa_id TEXT REFERENCES tarefas (id);
  CREATE INDEX mensagens_por_tarefa ON mensagens (tarefa_id, seq) WHERE tarefa_id IS NOT NULL;
  `,
  // A revisão da entrega de uma tarefa. O template diz se pede revisão: o de antes, e os três de
  // fábrica, não pedem. A coluna não tem `CHECK`: quem confere o valor é o esquema do contrato, e um
  // valor novo (um bot revisor) não pede recriar a tabela. A tarefa guarda quantas vezes seguidas o
  // juiz a reprovou e o que a última reprovação apontou, para a tentativa seguinte ler; os dois são
  // do servidor e não saem pela API. A passagem guarda o que a revisão disse.
  `
  ALTER TABLE templates ADD COLUMN revisao TEXT NOT NULL DEFAULT 'nenhuma';
  ALTER TABLE tarefas ADD COLUMN reprovacoes INTEGER NOT NULL DEFAULT 0;
  ALTER TABLE tarefas ADD COLUMN nota_da_revisao TEXT;
  ALTER TABLE tarefa_passagens ADD COLUMN nota TEXT;
  `,
  // O que a tarefa gastou, somado em todas as tentativas dela e nos turnos do juiz que a revisaram.
  // A duração é o servidor que mede, e toda tarefa tem uma: a de antes fica em zero. O custo e os
  // tokens são o que o motor informou, e ficam nulos enquanto nenhum turno informou: zero diria que
  // o turno saiu de graça. Não há linha por tentativa: a conta é uma só, na tarefa.
  `
  ALTER TABLE tarefas ADD COLUMN duracao_ms INTEGER NOT NULL DEFAULT 0;
  ALTER TABLE tarefas ADD COLUMN custo_usd REAL;
  ALTER TABLE tarefas ADD COLUMN tokens_entrada INTEGER;
  ALTER TABLE tarefas ADD COLUMN tokens_saida INTEGER;
  `,
  // As rotinas: um horário e o molde de uma tarefa que cada disparo cria em Pronta. A frequência e
  // o resultado de uma execução são texto, como o desfecho da tarefa: quem confere é o contrato. A
  // rotina ligada sempre sabe o próximo horário. O histórico some com a rotina; a tarefa criada
  // fica, e perde a referência. O índice das tarefas por rotina serve à regra de não acumular.
  `
  CREATE TABLE rotinas (
    id TEXT PRIMARY KEY,
    ambiente_id TEXT NOT NULL REFERENCES ambientes (id),
    bot_id TEXT NOT NULL REFERENCES bots (id),
    template_id TEXT REFERENCES templates (id),
    titulo TEXT NOT NULL,
    descricao TEXT NOT NULL,
    prioridade INTEGER NOT NULL CHECK (prioridade >= 0),
    frequencia TEXT NOT NULL,
    hora INTEGER NOT NULL CHECK (hora BETWEEN 0 AND 23),
    minuto INTEGER NOT NULL CHECK (minuto BETWEEN 0 AND 59),
    dia_da_semana INTEGER CHECK (dia_da_semana BETWEEN 0 AND 6),
    fuso TEXT NOT NULL,
    ligada INTEGER NOT NULL DEFAULT 0 CHECK (ligada IN (0, 1)),
    proximo_disparo INTEGER,
    criada_em INTEGER NOT NULL,
    atualizada_em INTEGER NOT NULL,
    CHECK (ligada = 0 OR proximo_disparo IS NOT NULL)
  ) STRICT;

  CREATE TABLE rotina_execucoes (
    id TEXT PRIMARY KEY,
    rotina_id TEXT NOT NULL REFERENCES rotinas (id) ON DELETE CASCADE,
    momento INTEGER NOT NULL,
    origem TEXT NOT NULL,
    resultado TEXT NOT NULL,
    causa TEXT,
    tarefa_id TEXT REFERENCES tarefas (id),
    criada_em INTEGER NOT NULL
  ) STRICT;

  CREATE INDEX execucoes_por_rotina ON rotina_execucoes (rotina_id, criada_em, id);
  ALTER TABLE tarefas ADD COLUMN rotina_id TEXT REFERENCES rotinas (id) ON DELETE SET NULL;
  CREATE INDEX tarefas_por_rotina ON tarefas (rotina_id) WHERE rotina_id IS NOT NULL;
  `,
  // A revisão por bot: o template guarda qual bot revisa a entrega e, se houver, qual template o
  // revisor segue. Os templates anteriores ficam sem eles. Sem `ON DELETE SET NULL`: o template usado
  // como revisor por outro não se apaga enquanto estiver em uso (`templateEmUso`).
  `
  ALTER TABLE templates ADD COLUMN revisor_bot_id TEXT REFERENCES bots (id);
  ALTER TABLE templates ADD COLUMN revisor_template_id TEXT REFERENCES templates (id);
  `,
  // Paginação das tarefas arquivadas: busca por ambiente da última arquivada para a mais antiga,
  // usando comparação de tupla `(arquivada_em, id) < (?, ?)` direto no índice parcial.
  `
  CREATE INDEX tarefas_arquivadas_por_ambiente ON tarefas (ambiente_id, arquivada_em DESC, id DESC)
    WHERE arquivada_em IS NOT NULL;
  `,
  // O canal usa a pasta do ambiente. O pedido guarda a ordem autorizada e a chave de reenvio.
  // Só nasce uma etapa por vez. A entrega é a resposta da tarefa concluída, que já é imutável.
  `
  CREATE TABLE canais (
    ambiente_id TEXT PRIMARY KEY REFERENCES ambientes (id) ON DELETE CASCADE,
    membros TEXT NOT NULL,
    lider_id TEXT REFERENCES bots (id)
  ) STRICT;
  CREATE TABLE pedidos_canal (
    id TEXT PRIMARY KEY,
    ambiente_id TEXT NOT NULL REFERENCES canais (ambiente_id),
    chave TEXT NOT NULL,
    texto TEXT NOT NULL,
    ordem_inicial TEXT NOT NULL,
    ordem TEXT NOT NULL,
    aguarda TEXT REFERENCES tarefas (id),
    parado INTEGER NOT NULL DEFAULT 0,
    criado_em INTEGER NOT NULL,
    UNIQUE (ambiente_id, chave)
  ) STRICT;
  CREATE INDEX pedidos_por_canal ON pedidos_canal (ambiente_id, criado_em DESC, id DESC);
  CREATE INDEX repasses_pendentes ON pedidos_canal (aguarda) WHERE aguarda IS NOT NULL;
  CREATE TABLE etapas_canal (
    tarefa_id TEXT PRIMARY KEY REFERENCES tarefas (id),
    pedido_id TEXT NOT NULL REFERENCES pedidos_canal (id),
    posicao INTEGER NOT NULL,
    UNIQUE (pedido_id, posicao)
  ) STRICT;
  CREATE TABLE fluxos_canal (
    id TEXT PRIMARY KEY,
    ambiente_id TEXT NOT NULL REFERENCES canais (ambiente_id),
    nome TEXT NOT NULL,
    ordem TEXT NOT NULL,
    UNIQUE (ambiente_id, nome)
  ) STRICT;
  `,
  `
  CREATE TABLE perfis_bot (
    bot_id TEXT PRIMARY KEY REFERENCES bots(id),
    funcao TEXT NOT NULL,
    titulo TEXT NOT NULL,
    proxima TEXT NOT NULL,
    versao INTEGER NOT NULL CHECK(versao > 0),
    skill TEXT NOT NULL,
    memoria TEXT NOT NULL
  ) STRICT;
  ALTER TABLE pedidos_canal ADD COLUMN compartilhamento TEXT;
  ALTER TABLE rotinas ADD COLUMN ordem_canal TEXT;
  `,
  // Plano de controle da integração Google: metadados da conexão (sem tokens, que moram só em
  // `<AWIKA_DADOS>/acessos/google`), permissões por bot/serviço (padrão desligado) e aprovações
  // explícitas para ações externas de escrita.
  `
  CREATE TABLE integracao_google (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    versao_conexao INTEGER NOT NULL DEFAULT 0 CHECK (versao_conexao >= 0),
    conectada INTEGER NOT NULL DEFAULT 0 CHECK (conectada IN (0, 1)),
    conta_rotulo TEXT,
    escopos_concedidos TEXT NOT NULL DEFAULT '[]',
    conectada_em INTEGER,
    atualizada_em INTEGER NOT NULL
  ) STRICT;

  CREATE TABLE bot_permissoes_google (
    bot_id TEXT NOT NULL REFERENCES bots (id) ON DELETE CASCADE,
    servico TEXT NOT NULL CHECK (servico IN ('gmail', 'calendar', 'drive', 'docs', 'slides', 'sheets')),
    leitura INTEGER NOT NULL DEFAULT 0 CHECK (leitura IN (0, 1)),
    escrita INTEGER NOT NULL DEFAULT 0 CHECK (escrita IN (0, 1)),
    atualizada_em INTEGER NOT NULL,
    PRIMARY KEY (bot_id, servico)
  ) STRICT;

  CREATE TABLE google_aprovacoes (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL REFERENCES bots (id) ON DELETE CASCADE,
    versao_conexao INTEGER NOT NULL,
    servico TEXT NOT NULL CHECK (servico IN ('gmail', 'calendar', 'drive', 'docs', 'slides', 'sheets')),
    operacao TEXT NOT NULL,
    destino TEXT NOT NULL,
    resumo TEXT NOT NULL,
    estado TEXT NOT NULL CHECK (estado IN ('pendente', 'aprovada', 'negada', 'consumida', 'expirada')),
    criada_em INTEGER NOT NULL,
    expira_em INTEGER NOT NULL,
    resolvida_em INTEGER,
    resolvida_por TEXT REFERENCES dispositivos (id)
  ) STRICT;

  CREATE INDEX google_aprovacoes_pendentes ON google_aprovacoes (estado, criada_em);
  `,
];

/** A versão do esquema que este servidor grava: o `user_version` depois de todas as migrações. */
export const VERSAO_DO_ESQUEMA = MIGRACOES.length;

/**
 * O banco foi gravado por uma versão mais nova do servidor, com migrações que esta não conhece.
 * Ler ou gravar nele seria interpretar um esquema que este código nunca viu.
 */
export class EsquemaMaisNovo extends Error {
  readonly versao: number;

  constructor(versao: number) {
    super(
      `O banco é do esquema ${versao}, mais novo que o ${VERSAO_DO_ESQUEMA} que esta versão do servidor conhece: use a versão do servidor que o gravou, ou uma mais nova.`,
    );
    this.name = 'EsquemaMaisNovo';
    this.versao = versao;
  }
}

/** As tabelas e os índices que o esquema completo tem. A abertura confere que estão todos. */
const OBJETOS_DO_ESQUEMA: readonly { tipo: 'table' | 'index'; nome: string }[] = [
  { tipo: 'table', nome: 'dispositivos' },
  { tipo: 'table', nome: 'codigos_pareamento' },
  { tipo: 'table', nome: 'bots' },
  { tipo: 'table', nome: 'mensagens' },
  { tipo: 'table', nome: 'aprovacoes' },
  { tipo: 'table', nome: 'templates' },
  { tipo: 'table', nome: 'ambientes' },
  { tipo: 'table', nome: 'tarefas' },
  { tipo: 'table', nome: 'tarefa_passagens' },
  { tipo: 'table', nome: 'rotinas' },
  { tipo: 'table', nome: 'rotina_execucoes' },
  { tipo: 'table', nome: 'canais' },
  { tipo: 'table', nome: 'pedidos_canal' },
  { tipo: 'table', nome: 'etapas_canal' },
  { tipo: 'table', nome: 'fluxos_canal' },
  { tipo: 'table', nome: 'perfis_bot' },
  { tipo: 'table', nome: 'integracao_google' },
  { tipo: 'table', nome: 'bot_permissoes_google' },
  { tipo: 'table', nome: 'google_aprovacoes' },
  { tipo: 'index', nome: 'pedidos_por_canal' },
  { tipo: 'index', nome: 'repasses_pendentes' },
  { tipo: 'index', nome: 'aprovacoes_pendentes' },
  { tipo: 'index', nome: 'aprovacoes_por_mensagem' },
  { tipo: 'index', nome: 'tarefas_por_ambiente' },
  { tipo: 'index', nome: 'tarefas_da_fila' },
  { tipo: 'index', nome: 'tarefa_rodando_por_ambiente' },
  { tipo: 'index', nome: 'tarefa_rodando_por_bot' },
  { tipo: 'index', nome: 'mensagens_por_tarefa' },
  { tipo: 'index', nome: 'execucoes_por_rotina' },
  { tipo: 'index', nome: 'tarefas_por_rotina' },
  { tipo: 'index', nome: 'tarefas_arquivadas_por_ambiente' },
  { tipo: 'index', nome: 'google_aprovacoes_pendentes' },
];

/**
 * O banco diz estar na versão atual do esquema, mas falta uma tabela ou um índice dela: alguém
 * mexeu no arquivo à mão, ou ele se corrompeu. O servidor não sobe para falhar pedido a pedido.
 */
export class EsquemaIncompleto extends Error {
  readonly faltam: readonly string[];

  constructor(faltam: readonly string[]) {
    super(`O banco está na versão ${VERSAO_DO_ESQUEMA} do esquema, mas faltam objetos dela: ${faltam.join(', ')}. Restaure um backup.`);
    this.name = 'EsquemaIncompleto';
    this.faltam = faltam;
  }
}

/** Recusa o banco a que falta uma tabela ou um índice do esquema completo. */
export function exigirObjetosDoEsquema(banco: Banco): void {
  const linhas = banco.prepare("SELECT type, name FROM sqlite_schema WHERE type IN ('table', 'index')").all() as { type: string; name: string }[];
  const existentes = new Set(linhas.map((linha) => `${linha.type}:${linha.name}`));
  const faltam = OBJETOS_DO_ESQUEMA.filter((objeto) => !existentes.has(`${objeto.tipo}:${objeto.nome}`)).map((objeto) => objeto.nome);
  if (faltam.length > 0) throw new EsquemaIncompleto(faltam);
}

/** Recusa o esquema que este servidor não conhece. A abertura do banco e a conferência do backup passam por aqui. */
export function exigirEsquemaConhecido(versao: number): void {
  if (versao > VERSAO_DO_ESQUEMA) throw new EsquemaMaisNovo(versao);
}

/** `ate` aplica só as primeiras migrações: serve ao teste que abre um banco de uma versão anterior. */
export function abrirBanco(arquivo: string, ate = MIGRACOES.length): Banco {
  if (arquivo !== ':memory:') mkdirSync(path.dirname(arquivo), { recursive: true });
  const banco = new DatabaseSync(arquivo);
  let versao: number;
  try {
    // A versão é lida antes de qualquer gravação: um banco de esquema mais novo sai daqui como
    // chegou, sem diário, sem chave estrangeira ligada e sem migração.
    banco.exec('PRAGMA busy_timeout = 5000;');
    ({ user_version: versao } = banco.prepare('PRAGMA user_version').get() as { user_version: number });
    exigirEsquemaConhecido(versao);
  } catch (erro) {
    banco.close();
    throw erro;
  }
  banco.exec('PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;');

  for (let i = versao; i < ate; i += 1) {
    banco.exec('BEGIN');
    try {
      banco.exec(MIGRACOES[i] ?? '');
      banco.exec(`PRAGMA user_version = ${i + 1}`);
      banco.exec('COMMIT');
    } catch (erro) {
      banco.exec('ROLLBACK');
      throw erro;
    }
  }
  if (ate === MIGRACOES.length) {
    try {
      exigirObjetosDoEsquema(banco);
    } catch (erro) {
      banco.close();
      throw erro;
    }
  }
  return banco;
}

/**
 * Roda as gravações de `passos` como uma só: ou todas ficam no banco, ou nenhuma. A transação já
 * começa com a trava de escrita, para um comando de administração em outro processo não se meter
 * no meio. Não se usa dentro de outra transação.
 */
export function emTransacao<T>(banco: Banco, passos: () => T): T {
  banco.exec('BEGIN IMMEDIATE');
  try {
    const resultado = passos();
    banco.exec('COMMIT');
    return resultado;
  } catch (erro) {
    banco.exec('ROLLBACK');
    throw erro;
  }
}
