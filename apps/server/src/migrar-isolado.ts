import { createHash } from 'node:crypto';
import { constants, copyFileSync, existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { EsquemaBot, MOTOR_PADRAO } from '@awikabot/core';
import { BackupRecusado, conferirBanco } from './backup';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import { escreverTar, lerTar, TarInvalido, type EntradaTar } from './tar';

const BANCO = 'awikabot.db';
const SESSOES = 'sessoes-isoladas';
const TRABALHO = 'trabalho';
const NOMES_PROIBIDOS = new Set([
  '',
  '.',
  '..',
  'auth.json',
  '.credentials.json',
  'antigravity-oauth-token',
  '.gemini',
  'chave-antigravity',
  'acessos',
]);

export type AcessoMigracao = 'assinatura' | 'chave';

export interface OpcoesMigracao {
  /** Caminho do arquivo `.tar` gerado pelo backup do Compose. */
  origem: string;
  /** Caminho do arquivo `.tar` isolado a ser gravado (não pode existir). */
  destino: string;
  /** Caminho absoluto Linux de `AWIKA_DADOS` onde o backup será restaurado (ex.: `/var/lib/awikabot/dados`). */
  pastaDadosDestino: string;
  /** Acesso padrão para bots com `acesso IS NULL` (padrão: `assinatura`). */
  acessoPadrao?: {
    'claude-code'?: AcessoMigracao;
    codex?: AcessoMigracao;
  };
  /** Quando `true` (padrão), exige e confere `<origem>.sha256` antes de abrir o tar. */
  verificarSha256?: boolean;
  /** Quando `false` (padrão), recusa a migração se alguma `sessao_motor` do banco não tiver arquivo correspondente. */
  permitirSessoesAusentes?: boolean;
}

export interface ResumoMigracao {
  arquivo: string;
  sha256Arquivo: string;
  bytes: number;
  tarSha256: string;
  bancoSha256: string;
  versaoDoEsquema: number;
  bots: number;
  mensagens: number;
  aparelhosAtivos: number;
  referenciasConversa: number;
  referenciasTarefa: number;
  sessoesMigradas: { claude: number; codex: number };
  sessoesAusentes: number;
  arquivosNaoAtribuidos: { claude: number; codex: number };
  arquivosTrabalho: number;
}

/** Recusa segura da migração; nunca inclui conteúdo de conversa ou credencial. */
export class MigracaoRecusada extends Error {
  constructor(mensagem: string) {
    super(mensagem);
    this.name = 'MigracaoRecusada';
  }
}

function sha256(bytes: Buffer): string {
  return createHash('sha256').update(bytes).digest('hex');
}

/**
 * Codifica um caminho absoluto POSIX no nome da pasta de projeto usada pelo Claude Code
 * em `$CLAUDE_CONFIG_DIR/projects/<slug>`. Qualquer caractere fora de `[A-Za-z0-9-]` vira `-`.
 */
export function codificarProjetoClaude(caminhoPosix: string): string {
  return caminhoPosix.replace(/[^a-zA-Z0-9-]/g, '-');
}

/**
 * Mesma regra de caminho de `isolamento.ts`: caminho absoluto Linux sem links lógicos,
 * fora de `/data`, com caracteres ASCII seguros.
 */
export function validarPastaDeDadosIsolada(caminho: string): string {
  const normalizado = caminho.length > 1 && caminho.endsWith('/') ? caminho.slice(0, -1) : caminho;
  if (
    !/^\/[a-zA-Z0-9._/-]+$/.test(normalizado) ||
    normalizado === '/' ||
    normalizado === '/data' ||
    normalizado.startsWith('/data/') ||
    normalizado.includes('//') ||
    normalizado.split('/').some((parte) => parte === '.' || parte === '..')
  ) {
    throw new MigracaoRecusada('Informe um caminho absoluto Linux válido para AWIKA_DADOS (fora de /data, sem ".." nem "//").');
  }
  return normalizado;
}

function temCaractereInvalido(texto: string): boolean {
  for (let i = 0; i < texto.length; i += 1) {
    const codigo = texto.charCodeAt(i);
    if (codigo < 0x20 || texto[i] === '\\') return true;
  }
  return false;
}

function conferirSegmentosSeguros(nome: string): string[] {
  const partes = nome.split('/');
  for (const parte of partes) {
    if (NOMES_PROIBIDOS.has(parte) || temCaractereInvalido(parte)) {
      throw new MigracaoRecusada('O backup contém entrada fora do escopo ou nome reservado de credencial.');
    }
  }
  return partes;
}

function conferirEntradaCompose(entrada: EntradaTar): void {
  const { nome, tipo } = entrada;
  if (nome === BANCO) {
    if (tipo !== 'arquivo') throw new MigracaoRecusada('O banco dentro do backup precisa ser um arquivo regular.');
    return;
  }
  const partes = conferirSegmentosSeguros(nome);
  const raiz = partes[0];
  if (raiz === TRABALHO) return;
  if (raiz === 'claude') {
    if (partes.length === 1 && tipo === 'diretorio') return;
    if (partes[1] === 'projects') return;
    throw new MigracaoRecusada('O backup do Compose contém entrada não permitida sob claude/.');
  }
  if (raiz === 'codex') {
    if (partes.length === 1 && tipo === 'diretorio') return;
    if (partes[1] === 'sessions') return;
    throw new MigracaoRecusada('O backup do Compose contém entrada não permitida sob codex/.');
  }
  throw new MigracaoRecusada('O backup de origem não segue o formato esperado do Compose.');
}

/** Espelho exato de `conferir_nome` em `deploy/backup-isolado.py`. */
function conferirEntradaIsolada(entrada: EntradaTar): void {
  const { nome, tipo } = entrada;
  if (nome === BANCO) {
    if (tipo !== 'arquivo') throw new MigracaoRecusada('Banco de saída inválido.');
    return;
  }
  const partes = conferirSegmentosSeguros(nome);
  const ehPasta = tipo === 'diretorio';
  const raiz = partes[0];
  if ((raiz !== TRABALHO && raiz !== SESSOES) || (!ehPasta && partes.length <= 1)) {
    throw new MigracaoRecusada('Entrada de saída fora do escopo do formato isolado.');
  }
  if (raiz === SESSOES) {
    const motorOk = partes.length < 2 || partes[1] === MOTOR_PADRAO || partes[1] === MOTOR_CODEX || partes[1] === MOTOR_ANTIGRAVITY;
    const acessoOk = partes.length < 3 || partes[2] === 'assinatura' || partes[2] === 'chave';
    const idsOk = partes.slice(3, 5).every((p) => /^[A-Za-z0-9]+$/.test(p));
    if (!motorOk || !acessoOk || !idsOk || (!ehPasta && partes.length <= 5)) {
      throw new MigracaoRecusada('Estrutura de sessão isolada incompatível com restaurar.sh --isolado.');
    }
  }
}

interface ReferenciaDeSessao {
  tipo: 'conversa' | 'tarefa';
  botId: string;
  tarefaId: string | null;
  ambienteId: string | null;
  motor: string;
  acesso: AcessoMigracao;
  sessaoMotor: string;
}

function conferirSessaoValida(sessao: string): void {
  if (sessao === '' || sessao === '.' || sessao === '..' || sessao.includes('/') || temCaractereInvalido(sessao)) {
    throw new MigracaoRecusada('Identificador de sessão do motor fora do formato esperado no banco.');
  }
}

function conferirIdValido(id: string, rotulo: string): void {
  if (!EsquemaBot.shape.id.safeParse(id).success) {
    throw new MigracaoRecusada(`Identificador de ${rotulo} fora do formato esperado no banco.`);
  }
}

function lerReferenciasDoBanco(
  arquivoBanco: string,
  acessoPadrao: { 'claude-code': AcessoMigracao; codex: AcessoMigracao },
): { referencias: ReferenciaDeSessao[]; resumoBanco: ReturnType<typeof conferirBanco> } {
  const resumoBanco = conferirBanco(arquivoBanco);
  let db: DatabaseSync | null = null;
  try {
    db = new DatabaseSync(arquivoBanco, { readOnly: true });
    const emAndamento = db.prepare("SELECT 1 FROM mensagens WHERE estado = 'em_andamento' LIMIT 1").get();
    if (emAndamento) {
      throw new MigracaoRecusada('Há turno em andamento no banco do backup. Gere o backup com o servidor ocioso.');
    }

    const colunasBots = new Set(
      (db.prepare('PRAGMA table_info(bots)').all() as { name: string }[]).map((coluna) => coluna.name),
    );
    const temMotor = colunasBots.has('motor');
    const temAcesso = colunasBots.has('acesso');

    const sqlBots = `SELECT id, ${temMotor ? 'motor' : `'${MOTOR_PADRAO}' AS motor`}, ${temAcesso ? 'acesso' : 'NULL AS acesso'}, sessao_motor FROM bots WHERE sessao_motor IS NOT NULL`;
    const linhasBots = db.prepare(sqlBots).all() as {
      id: string;
      motor: string;
      acesso: string | null;
      sessao_motor: string;
    }[];

    const resolverAcesso = (motor: string, acessoBanco: string | null): AcessoMigracao => {
      if (acessoBanco === 'assinatura' || acessoBanco === 'chave') return acessoBanco;
      if (acessoBanco !== null) throw new MigracaoRecusada('Modo de acesso desconhecido no banco.');
      return motor === MOTOR_CODEX ? acessoPadrao.codex : acessoPadrao['claude-code'];
    };

    const referencias: ReferenciaDeSessao[] = [];
    for (const linha of linhasBots) {
      conferirIdValido(linha.id, 'bot');
      conferirSessaoValida(linha.sessao_motor);
      referencias.push({
        tipo: 'conversa',
        botId: linha.id,
        tarefaId: null,
        ambienteId: null,
        motor: linha.motor,
        acesso: resolverAcesso(linha.motor, linha.acesso),
        sessaoMotor: linha.sessao_motor,
      });
    }

    const temTarefas = db.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tarefas'").get();
    if (temTarefas) {
      const sqlTarefas = `
        SELECT t.id AS tarefa_id, t.ambiente_id, t.bot_id, t.sessao_motor,
               ${temMotor ? 'b.motor' : `'${MOTOR_PADRAO}' AS motor`},
               ${temAcesso ? 'b.acesso' : 'NULL AS acesso'}
        FROM tarefas t
        JOIN bots b ON b.id = t.bot_id
        WHERE t.sessao_motor IS NOT NULL
      `;
      const linhasTarefas = db.prepare(sqlTarefas).all() as {
        tarefa_id: string;
        ambiente_id: string;
        bot_id: string;
        sessao_motor: string;
        motor: string;
        acesso: string | null;
      }[];
      for (const linha of linhasTarefas) {
        conferirIdValido(linha.bot_id, 'bot');
        conferirIdValido(linha.tarefa_id, 'tarefa');
        conferirIdValido(linha.ambiente_id, 'ambiente');
        conferirSessaoValida(linha.sessao_motor);
        referencias.push({
          tipo: 'tarefa',
          botId: linha.bot_id,
          tarefaId: linha.tarefa_id,
          ambienteId: linha.ambiente_id,
          motor: linha.motor,
          acesso: resolverAcesso(linha.motor, linha.acesso),
          sessaoMotor: linha.sessao_motor,
        });
      }
    }

    return { referencias, resumoBanco };
  } finally {
    if (db?.isOpen) db.close();
  }
}

function conferirSha256DaOrigem(origem: string, bytes: Buffer): void {
  const arquivoSha = `${origem}.sha256`;
  if (!existsSync(arquivoSha)) {
    throw new MigracaoRecusada('Arquivo .sha256 do backup de origem ausente.');
  }
  const conteudo = readFileSync(arquivoSha, 'utf8');
  const casado = /^([0-9a-f]{64}) [ *][^\r\n]+\r?\n?$/.exec(conteudo);
  if (!casado?.[1]) {
    throw new MigracaoRecusada('Formato inválido no arquivo .sha256 do backup de origem.');
  }
  if (sha256(bytes) !== casado[1]) {
    throw new MigracaoRecusada('O backup de origem não confere com o seu arquivo .sha256.');
  }
}

function publicarNovo(origem: string, destino: string): void {
  const ocupado = (erro: unknown): boolean => (erro as NodeJS.ErrnoException).code === 'EEXIST';
  try {
    linkSync(origem, destino);
  } catch (erro) {
    if (ocupado(erro)) throw new MigracaoRecusada('O arquivo de destino já existe; escolha um nome novo.');
    try {
      copyFileSync(origem, destino, constants.COPYFILE_EXCL);
    } catch (falha) {
      if (ocupado(falha)) throw new MigracaoRecusada('O arquivo de destino já existe; escolha um nome novo.');
      rmSync(destino, { force: true });
      throw falha;
    }
  }
}

function garantirAncestrais(
  diretorios: Map<string, { modo: number; mtime: number }>,
  caminho: string,
  mtime: number,
  incluirProprio = false,
): void {
  const partes = caminho.split('/');
  const limite = incluirProprio ? partes.length : partes.length - 1;
  for (let i = 1; i <= limite; i += 1) {
    const ancestral = partes.slice(0, i).join('/');
    if (!diretorios.has(ancestral)) {
      diretorios.set(ancestral, { modo: 0o700, mtime });
    }
  }
}

/**
 * Converte um backup `.tar` do Docker Compose (com `claude/projects/` e `codex/sessions/`) em um
 * backup `.tar` + `.tar.sha256` no formato aceito diretamente por `deploy/restaurar.sh --isolado`.
 *
 * Não modifica o backup original, não toca em diretórios ativos do servidor e nunca inclui logins
 * ou chaves de API.
 */
export function migrarBackupCompose(opcoes: OpcoesMigracao): ResumoMigracao {
  const pastaDadosDestino = validarPastaDeDadosIsolada(opcoes.pastaDadosDestino);
  const origem = path.resolve(opcoes.origem);
  const destino = path.resolve(opcoes.destino);
  const destinoSha = `${destino}.sha256`;

  if (!existsSync(origem)) throw new MigracaoRecusada('O arquivo de backup de origem não existe.');
  const infoOrigem = lstatSync(origem);
  if (!infoOrigem.isFile()) throw new MigracaoRecusada('O backup de origem precisa ser um arquivo regular.');
  if (existsSync(destino) || existsSync(destinoSha)) {
    throw new MigracaoRecusada('O arquivo de destino (ou o .sha256 dele) já existe; escolha um nome novo.');
  }

  const bytesOrigem = readFileSync(origem);
  if (opcoes.verificarSha256 !== false) conferirSha256DaOrigem(origem, bytesOrigem);

  let entradasOrigem: EntradaTar[];
  try {
    entradasOrigem = lerTar(bytesOrigem);
  } catch (erro) {
    if (erro instanceof TarInvalido) throw new MigracaoRecusada(`Backup de origem inválido: ${erro.message}`);
    throw erro;
  }

  for (const entrada of entradasOrigem) conferirEntradaCompose(entrada);

  const entradaBanco = entradasOrigem.find((e): e is Extract<EntradaTar, { tipo: 'arquivo' }> => e.nome === BANCO && e.tipo === 'arquivo');
  if (!entradaBanco) throw new MigracaoRecusada('O backup de origem não contém awikabot.db.');
  const bancoSha256 = sha256(entradaBanco.conteudo);

  const acessoPadrao = {
    'claude-code': opcoes.acessoPadrao?.['claude-code'] ?? 'assinatura',
    codex: opcoes.acessoPadrao?.codex ?? 'assinatura',
  };

  mkdirSync(path.dirname(destino), { recursive: true });
  const area = mkdtempSync(path.join(path.dirname(destino), '.awikabot-migrar-'));
  try {
    const bancoTemp = path.join(area, BANCO);
    writeFileSync(bancoTemp, entradaBanco.conteudo);
    let referencias: ReferenciaDeSessao[];
    let resumoBanco: ReturnType<typeof conferirBanco>;
    try {
      ({ referencias, resumoBanco } = lerReferenciasDoBanco(bancoTemp, acessoPadrao));
    } catch (erro) {
      if (erro instanceof BackupRecusado) throw new MigracaoRecusada(erro.message);
      throw erro;
    }

    const arquivosClaude = entradasOrigem.filter(
      (e): e is Extract<EntradaTar, { tipo: 'arquivo' }> => e.tipo === 'arquivo' && e.nome.startsWith('claude/projects/'),
    );
    const arquivosCodex = entradasOrigem.filter(
      (e): e is Extract<EntradaTar, { tipo: 'arquivo' }> => e.tipo === 'arquivo' && e.nome.startsWith('codex/sessions/'),
    );
    const entradasTrabalho = entradasOrigem.filter((e) => e.nome === TRABALHO || e.nome.startsWith(`${TRABALHO}/`));

    const diretoriosSaida = new Map<string, { modo: number; mtime: number }>();
    const arquivosSaida = new Map<string, Extract<EntradaTar, { tipo: 'arquivo' }>>();
    const hashesEsperados = new Map<string, string>([[BANCO, bancoSha256]]);

    // A raiz de sessões isoladas é obrigatória no formato isolado mesmo quando vazia.
    diretoriosSaida.set(SESSOES, { modo: 0o700, mtime: entradaBanco.mtime });

    let arquivosTrabalho = 0;
    for (const item of entradasTrabalho) {
      if (item.tipo === 'diretorio') {
        garantirAncestrais(diretoriosSaida, item.nome, item.mtime, true);
      } else {
        garantirAncestrais(diretoriosSaida, item.nome, item.mtime);
        const modo = item.modo & 0o100 ? 0o700 : 0o600;
        arquivosSaida.set(item.nome, { ...item, modo });
        hashesEsperados.set(item.nome, sha256(item.conteudo));
        arquivosTrabalho += 1;
      }
    }

    const usadosClaude = new Set<string>();
    const usadosCodex = new Set<string>();
    let migradasClaude = 0;
    let migradasCodex = 0;
    let sessoesAusentes = 0;

    for (const ref of referencias) {
      const escopo = ref.tarefaId ?? 'conversa';
      if (ref.motor === MOTOR_PADRAO) {
        const nomeArquivo = `${ref.sessaoMotor}.jsonl`;
        let candidatos = arquivosClaude.filter((item) => {
          const partes = item.nome.split('/');
          return partes.length === 4 && partes[3] === nomeArquivo;
        });
        if (candidatos.length > 1) {
          const pastaCompose = ref.ambienteId ? `/data/trabalho/amb-${ref.ambienteId}` : `/data/trabalho/${ref.botId}`;
          const slugCompose = codificarProjetoClaude(pastaCompose);
          candidatos = candidatos.filter((item) => item.nome.split('/')[2] === slugCompose);
        }
        if (candidatos.length === 0) {
          sessoesAusentes += 1;
          continue;
        }
        if (candidatos.length > 1) {
          throw new MigracaoRecusada('Mais de um arquivo de sessão do Claude corresponde à mesma referência do banco.');
        }

        const escolhido = candidatos[0]!;
        const slugOrigem = escolhido.nome.split('/')[2]!;
        const pastaDestino = ref.ambienteId
          ? `${pastaDadosDestino}/trabalho/amb-${ref.ambienteId}`
          : `${pastaDadosDestino}/trabalho/${ref.botId}`;
        const slugDestino = codificarProjetoClaude(pastaDestino);
        const prefixoSaida = `${SESSOES}/${MOTOR_PADRAO}/${ref.acesso}/${ref.botId}/${escopo}/${slugDestino}`;

        const destinoArquivo = `${prefixoSaida}/${nomeArquivo}`;
        if (arquivosSaida.has(destinoArquivo)) {
          throw new MigracaoRecusada('Duas referências do banco apontam para o mesmo arquivo isolado do Claude.');
        }
        garantirAncestrais(diretoriosSaida, destinoArquivo, escolhido.mtime);
        arquivosSaida.set(destinoArquivo, {
          tipo: 'arquivo',
          nome: destinoArquivo,
          modo: 0o600,
          mtime: escolhido.mtime,
          conteudo: escolhido.conteudo,
        });
        hashesEsperados.set(destinoArquivo, sha256(escolhido.conteudo));
        usadosClaude.add(escolhido.nome);

        // Migra também eventuais subarquivos associados à mesma sessão (`<slug>/<sessao>/...`).
        const prefixoAuxiliar = `claude/projects/${slugOrigem}/${ref.sessaoMotor}/`;
        for (const auxiliar of arquivosClaude) {
          if (!auxiliar.nome.startsWith(prefixoAuxiliar)) continue;
          const sufixo = auxiliar.nome.slice(prefixoAuxiliar.length);
          const destinoAux = `${prefixoSaida}/${ref.sessaoMotor}/${sufixo}`;
          if (arquivosSaida.has(destinoAux)) {
            throw new MigracaoRecusada('Conflito ao migrar arquivos auxiliares de sessão do Claude.');
          }
          garantirAncestrais(diretoriosSaida, destinoAux, auxiliar.mtime);
          arquivosSaida.set(destinoAux, {
            tipo: 'arquivo',
            nome: destinoAux,
            modo: 0o600,
            mtime: auxiliar.mtime,
            conteudo: auxiliar.conteudo,
          });
          hashesEsperados.set(destinoAux, sha256(auxiliar.conteudo));
          usadosClaude.add(auxiliar.nome);
        }
        migradasClaude += 1;
      } else if (ref.motor === MOTOR_CODEX) {
        const sufixoComHifen = `-${ref.sessaoMotor}.jsonl`;
        const nomeExato = `${ref.sessaoMotor}.jsonl`;
        const candidatos = arquivosCodex.filter((item) => {
          const base = item.nome.slice(item.nome.lastIndexOf('/') + 1);
          return base === nomeExato || base.endsWith(sufixoComHifen);
        });
        if (candidatos.length === 0) {
          sessoesAusentes += 1;
          continue;
        }
        if (candidatos.length > 1) {
          throw new MigracaoRecusada('Mais de um arquivo de sessão do Codex corresponde à mesma referência do banco.');
        }

        const escolhido = candidatos[0]!;
        const relativo = escolhido.nome.slice('codex/sessions/'.length);
        const destinoArquivo = `${SESSOES}/${MOTOR_CODEX}/${ref.acesso}/${ref.botId}/${escopo}/${relativo}`;
        if (arquivosSaida.has(destinoArquivo)) {
          throw new MigracaoRecusada('Duas referências do banco apontam para o mesmo arquivo isolado do Codex.');
        }
        garantirAncestrais(diretoriosSaida, destinoArquivo, escolhido.mtime);
        arquivosSaida.set(destinoArquivo, {
          tipo: 'arquivo',
          nome: destinoArquivo,
          modo: 0o600,
          mtime: escolhido.mtime,
          conteudo: escolhido.conteudo,
        });
        hashesEsperados.set(destinoArquivo, sha256(escolhido.conteudo));
        usadosCodex.add(escolhido.nome);
        migradasCodex += 1;
      } else {
        // O backup do Compose não inclui sessões de outros motores (ex.: Antigravity).
        sessoesAusentes += 1;
      }
    }

    if (sessoesAusentes > 0 && !opcoes.permitirSessoesAusentes) {
      throw new MigracaoRecusada(
        `${sessoesAusentes} referência(s) de sessão no banco não têm arquivo correspondente no backup do Compose. Use --permitir-sessoes-ausentes somente se quiser seguir sem essas sessões.`,
      );
    }

    // Monta as entradas em ordem determinística, com diretórios sempre antes dos filhos.
    const entradasSaida: EntradaTar[] = [
      {
        tipo: 'arquivo',
        nome: BANCO,
        modo: 0o600,
        mtime: entradaBanco.mtime,
        conteudo: entradaBanco.conteudo,
      },
    ];
    const nomesDiretorios = [...diretoriosSaida.keys()].sort((a, b) => a.localeCompare(b, 'en'));
    for (const nome of nomesDiretorios) {
      const meta = diretoriosSaida.get(nome)!;
      entradasSaida.push({ tipo: 'diretorio', nome, modo: meta.modo, mtime: meta.mtime });
    }
    const nomesArquivos = [...arquivosSaida.keys()].sort((a, b) => a.localeCompare(b, 'en'));
    for (const nome of nomesArquivos) {
      entradasSaida.push(arquivosSaida.get(nome)!);
    }

    for (const entrada of entradasSaida) conferirEntradaIsolada(entrada);

    const bytesSaida = escreverTar(entradasSaida);

    // Conferência ponta a ponta do tar gerado: leitura integral e hash de todos os arquivos.
    const conferidas = lerTar(bytesSaida);
    const arquivosConferidos = new Map<string, string>();
    for (const item of conferidas) {
      conferirEntradaIsolada(item);
      if (item.tipo === 'arquivo') arquivosConferidos.set(item.nome, sha256(item.conteudo));
    }
    if (arquivosConferidos.size !== hashesEsperados.size) {
      throw new MigracaoRecusada('A conferência final encontrou divergência na quantidade de arquivos migrados.');
    }
    for (const [nome, hashEsperado] of hashesEsperados) {
      if (arquivosConferidos.get(nome) !== hashEsperado) {
        throw new MigracaoRecusada('A conferência final detectou divergência de integridade em um arquivo migrado.');
      }
    }

    const tarSha256 = sha256(bytesSaida);
    const arquivoTemp = path.join(area, 'saida.tar');
    const shaTemp = path.join(area, 'saida.tar.sha256');
    writeFileSync(arquivoTemp, bytesSaida);
    writeFileSync(shaTemp, `${tarSha256}  ${path.basename(destino)}\n`, 'ascii');

    // Publica .sha256 antes do .tar, sem nunca sobrescrever destino existente.
    publicarNovo(shaTemp, destinoSha);
    try {
      publicarNovo(arquivoTemp, destino);
    } catch (erro) {
      rmSync(destinoSha, { force: true });
      throw erro;
    }

    const referenciasConversa = referencias.filter((r) => r.tipo === 'conversa').length;
    const referenciasTarefa = referencias.filter((r) => r.tipo === 'tarefa').length;

    return {
      arquivo: destino,
      sha256Arquivo: destinoSha,
      bytes: bytesSaida.length,
      tarSha256,
      bancoSha256,
      versaoDoEsquema: resumoBanco.versaoDoEsquema,
      bots: resumoBanco.bots,
      mensagens: resumoBanco.mensagens,
      aparelhosAtivos: resumoBanco.aparelhosAtivos,
      referenciasConversa,
      referenciasTarefa,
      sessoesMigradas: { claude: migradasClaude, codex: migradasCodex },
      sessoesAusentes,
      arquivosNaoAtribuidos: {
        claude: arquivosClaude.length - usadosClaude.size,
        codex: arquivosCodex.length - usadosCodex.size,
      },
      arquivosTrabalho,
    };
  } finally {
    rmSync(area, { recursive: true, force: true });
  }
}
