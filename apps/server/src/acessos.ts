import { spawn } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { MOTOR_PADRAO, type AcessoDoMotor, type Catalogo, type ModoDeAcesso } from '@awikabot/core';
import { MOTOR_ANTIGRAVITY, MOTOR_CODEX } from './catalogo';
import type { MotorReal } from './env';
import { ajustarAmbiente, type AjusteDoTurno } from './motor';

/**
 * O acesso de cada motor de agente: a assinatura, com o login feito no servidor pela ferramenta do
 * próprio motor, ou uma chave de API, que a pessoa guarda pelo app. Vale para o juiz e para todo bot
 * do motor que não escolheu o próprio acesso; o bot que escolheu roda com o dele, com a mesma chave
 * guardada para o motor.
 *
 * Tudo fica em `<AWIKA_DADOS>/acessos`, fora do banco e do backup, só para o dono:
 *   - `modos.json`: o modo escolhido de cada motor. Sem escolha, o motor roda com o ambiente da
 *     partida, como antes desta escolha existir;
 *   - `chave-<motor>`: a chave do Claude Code e a do Antigravity, que chegam ao processo do motor por
 *     uma variável do ambiente (`ANTHROPIC_API_KEY`, `GEMINI_API_KEY`);
 *   - `codex/`: a pasta do Codex (`CODEX_HOME`) do modo chave, com o login por chave que o próprio
 *     `codex login --with-api-key` grava. O `app-server` do Codex não lê a chave do ambiente, e o
 *     login por chave na pasta de sempre apagaria o da conta. Por ser outra pasta, as conversas de
 *     uma não existem na outra: quem troca o acesso do Codex esquece as sessões dos bots dele.
 *
 * A chave entra por `guardarChave` e só sai para o processo do motor. Nenhum método a devolve, e
 * nenhuma mensagem de erro a leva. O login da assinatura nunca é lido: só se confere se ele existe.
 */

/** Os motores cuja chave chega ao processo por uma variável do ambiente. */
export const VARIAVEL_DA_CHAVE: Readonly<Record<string, string>> = {
  [MOTOR_PADRAO]: 'ANTHROPIC_API_KEY',
  [MOTOR_ANTIGRAVITY]: 'GEMINI_API_KEY',
};
/** Variáveis que o Codex também aceitaria como chave em outros modos dele: nunca chegam a ele por engano. */
const VARIAVEIS_DE_CHAVE_DO_CODEX = ['CODEX_API_KEY', 'OPENAI_API_KEY'];
const CHAVES_DE_PARTIDA = new Set([...Object.values(VARIAVEL_DA_CHAVE), ...VARIAVEIS_DE_CHAVE_DO_CODEX, 'GOOGLE_API_KEY', 'ANTHROPIC_AUTH_TOKEN']);

/** Quanto o login por chave do Codex pode levar. Ele só grava o arquivo, sem rede. */
const PRAZO_DO_LOGIN_MS = 30_000;

export interface OpcoesDosAcessos {
  perfilIsolado?: (motor: MotorReal) => Pick<AcessoDoMotor, 'assinatura' | 'estadoLogin'>;
  sessoesIsoladas?: boolean;
  bloquearTerminal?: boolean;
  /** `<AWIKA_DADOS>/acessos`. */
  pasta: string;
  catalogo: Catalogo;
  /** O ambiente de cada motor na partida (`ambienteDoMotor`): diz onde ficam os logins da assinatura. */
  ambientes: Readonly<Record<string, Readonly<Record<string, string>>>>;
  /** O login por chave do Codex: o executável e o que vem antes de `login`. */
  codex: { binario: string; prefixo?: string[] };
}

/** O acesso depois de uma mudança, e se o motor passou a rodar de outro jeito. */
export interface AcessoMudado {
  acesso: AcessoDoMotor;
  mudou: boolean;
}

export class AcessosDosMotores {
  private readonly opcoes: OpcoesDosAcessos;
  private readonly protegidoNaPartida: boolean;
  private gravacoes = 0;
  private readonly turnosProtegidos = new Set<string>();
  private readonly turnosComTerminal = new Set<string>();

  constructor(opcoes: OpcoesDosAcessos) {
    this.opcoes = opcoes;
    this.protegidoNaPartida = !!opcoes.bloquearTerminal || Object.values(opcoes.ambientes)
      .some((ambiente) => Object.keys(ambiente).some((nome) => CHAVES_DE_PARTIDA.has(nome.toUpperCase()) && ambiente[nome]));
  }

  /** Todos os motores compartilham o volume. Mesmo uma chave inativa exige a proteção. */
  private haChave(): boolean {
    if (this.protegidoNaPartida || this.gravacoes > 0) return true;
    try {
      const pasta = lstatSync(this.opcoes.pasta, { throwIfNoEntry: false });
      if (!pasta) return false;
      // Uma queda pode deixar um arquivo parcial com a chave. Basta o nome, sem abrir o conteúdo.
      if (!pasta.isDirectory() || readdirSync(this.opcoes.pasta).some((nome) => /^chave-/i.test(nome) || nome === 'google')) return true;
      const codex = lstatSync(this.casaDoCodex(), { throwIfNoEntry: false });
      return !!codex && (!codex.isDirectory() || !!lstatSync(path.join(this.casaDoCodex(), 'auth.json'), { throwIfNoEntry: false }));
    } catch {
      return true;
    }
  }

  registrarTurno(token: string): void {
    // O processo pode conservar o ambiente inicial depois que a pessoa removeu a chave.
    if (this.haChave()) this.turnosProtegidos.add(token);
  }

  encerrarTurno(token: string): void {
    this.turnosProtegidos.delete(token);
    this.turnosComTerminal.delete(token);
  }

  terminalBloqueado(): boolean {
    return this.turnosProtegidos.size > 0 || this.haChave();
  }

  /** Reconfere de forma síncrona após o cartão, reservando o volume até o fim do turno. */
  reservarTerminal(token: string): boolean {
    if (this.terminalBloqueado()) return false;
    this.turnosComTerminal.add(token);
    return true;
  }

  /** O motor guarda as conversas num lugar que depende do acesso: trocar o acesso as perde. */
  trocaAsConversas(motor: string): boolean {
    return !!this.opcoes.sessoesIsoladas || motor === MOTOR_CODEX;
  }

  listar(): AcessoDoMotor[] {
    return this.motores().map((motor) => this.montar(motor.id, motor.nome, motor.pronto));
  }

  acesso(motor: string): AcessoDoMotor | null {
    const doCatalogo = this.motores().find((item) => item.id === motor);
    return doCatalogo ? this.montar(doCatalogo.id, doCatalogo.nome, doCatalogo.pronto) : null;
  }

  /** A chave só vale como modo depois de guardada. */
  escolher(motor: string, modo: ModoDeAcesso, antesDeTrocarPasta?: (motor: string) => void): AcessoMudado | 'nao_encontrado' | 'sem_chave' {
    const antes = this.acesso(motor);
    if (!antes) return 'nao_encontrado';
    if (modo === 'chave' && !antes.chaveGuardada) return 'sem_chave';
    if (modo !== antes.modo && this.trocaAsConversas(motor)) antesDeTrocarPasta?.(motor);
    this.gravarModo(motor, modo);
    const depois = this.acesso(motor);
    return depois ? { acesso: depois, mudou: depois.modo !== antes.modo } : 'nao_encontrado';
  }

  /** Guarda a chave, ou troca a guardada. O modo não muda: a chave vale quando a pessoa escolhê-la. */
  async guardarChave(motor: string, chave: string): Promise<AcessoDoMotor | 'nao_encontrado' | 'falhou' | 'terminal_em_uso'> {
    if (!this.acesso(motor)) return 'nao_encontrado';
    if (this.turnosComTerminal.size) return 'terminal_em_uso';
    this.gravacoes++;
    try {
      mkdirSync(this.opcoes.pasta, { recursive: true, mode: 0o700 });
      if (motor === MOTOR_CODEX) {
        if (!(await this.loginPorChaveDoCodex(chave))) return 'falhou';
      } else if (VARIAVEL_DA_CHAVE[motor] !== undefined) {
        gravarSoParaODono(this.arquivoDaChave(motor), `${chave}\n`);
      } else {
        return 'falhou';
      }
    } catch {
      // A mensagem do erro não sai daqui: em nenhum caso ela leva a chave, mas não se arrisca.
      return 'falhou';
    } finally {
      this.gravacoes--;
    }
    return this.acesso(motor) ?? 'nao_encontrado';
  }

  /** Apaga a chave guardada. Se ela estava em uso, o motor volta para a assinatura. */
  apagarChave(motor: string, antesDeTrocarPasta?: (motor: string) => void): AcessoMudado | 'nao_encontrado' {
    const antes = this.acesso(motor);
    if (!antes) return 'nao_encontrado';
    if (antes.modo === 'chave' && this.trocaAsConversas(motor)) antesDeTrocarPasta?.(motor);
    if (motor === MOTOR_CODEX) rmSync(path.join(this.casaDoCodex(), 'auth.json'), { force: true });
    else rmSync(this.arquivoDaChave(motor), { force: true });
    if (this.modos()[motor] === 'chave') this.gravarModo(motor, 'assinatura');
    const depois = this.acesso(motor);
    return depois ? { acesso: depois, mudou: depois.modo !== antes.modo } : 'nao_encontrado';
  }

  /**
   * O ajuste do ambiente do processo do motor num turno. Vale o acesso do bot, se ele escolheu um;
   * sem escolha do bot (`null`, e o juiz), vale o do motor.
   *
   * O bot que pediu a chave não muda para assinatura quando ela some. No Antigravity
   * isso vale também para o padrão do motor, para não usar a conta Google por engano.
   */
  ajusteDoTurno(motor: string, acessoDoBot: ModoDeAcesso | null = null): AjusteDoTurno {
    const escolhido = acessoDoBot ?? this.modos()[motor];
    // Nada escolhido: o motor roda com o ambiente da partida, como antes desta escolha existir.
    if (escolhido === undefined) return undefined;
    if (escolhido === 'chave') {
      if (motor === MOTOR_CODEX && this.chaveGuardada(motor)) {
        return { definir: { CODEX_HOME: this.casaDoCodex() }, tirar: VARIAVEIS_DE_CHAVE_DO_CODEX };
      }
      const variavel = VARIAVEL_DA_CHAVE[motor];
      const chave = variavel === undefined ? null : this.lerChave(motor);
      if (variavel !== undefined && chave !== null) return { definir: { [variavel]: chave }, tirar: [] };
      if (acessoDoBot === 'chave' || motor === MOTOR_ANTIGRAVITY) return 'sem_chave';
    }
    // A assinatura, ou a chave do motor que sumiu do disco: nenhuma chave chega ao motor, e vale o login da conta.
    const variavel = VARIAVEL_DA_CHAVE[motor];
    return { definir: {}, tirar: variavel !== undefined ? [variavel] : motor === MOTOR_CODEX ? VARIAVEIS_DE_CHAVE_DO_CODEX : [] };
  }

  /**
   * O acesso que vale para um bot: o dele, ou o do motor. `null` para um motor fora do catálogo.
   * Serve para saber se uma edição do bot muda o lugar onde o motor guarda as conversas. O bot que
   * pede a chave conta como chave mesmo sem ela guardada: a última conversa dele ficou na pasta dela.
   */
  acessoEfetivo(motor: string, acessoDoBot: ModoDeAcesso | null): ModoDeAcesso | null {
    const doMotor = this.acesso(motor);
    return doMotor ? (acessoDoBot ?? doMotor.modo) : null;
  }

  private motores(): Catalogo['motores'] {
    return this.opcoes.catalogo.motores.filter((motor) => motor.familia === 'agente');
  }

  private montar(motor: string, nome: string, pronto: boolean): AcessoDoMotor {
    const chaveGuardada = this.chaveGuardada(motor);
    const modo: ModoDeAcesso = this.modos()[motor] === 'chave' && (chaveGuardada || motor === MOTOR_ANTIGRAVITY) ? 'chave' : 'assinatura';
    const situacao = this.opcoes.perfilIsolado && (motor === MOTOR_PADRAO || motor === MOTOR_CODEX || motor === MOTOR_ANTIGRAVITY)
      ? this.opcoes.perfilIsolado(motor) : { assinatura: this.assinatura(motor) };
    return { motor, nome, pronto, modo, chaveGuardada, ...situacao };
  }

  private modos(): Record<string, ModoDeAcesso> {
    try {
      const lidos = JSON.parse(readFileSync(path.join(this.opcoes.pasta, 'modos.json'), 'utf8')) as unknown;
      if (typeof lidos !== 'object' || lidos === null || Array.isArray(lidos)) return {};
      const modos: Record<string, ModoDeAcesso> = {};
      for (const [motor, modo] of Object.entries(lidos)) {
        if (modo === 'assinatura' || modo === 'chave') modos[motor] = modo;
      }
      return modos;
    } catch {
      return {};
    }
  }

  private gravarModo(motor: string, modo: ModoDeAcesso): void {
    mkdirSync(this.opcoes.pasta, { recursive: true, mode: 0o700 });
    gravarSoParaODono(path.join(this.opcoes.pasta, 'modos.json'), `${JSON.stringify({ ...this.modos(), [motor]: modo }, null, 2)}\n`);
  }

  private arquivoDaChave(motor: string): string {
    // O motor vem do catálogo, nunca do pedido cru: o nome do arquivo não sai da pasta.
    return path.join(this.opcoes.pasta, `chave-${motor}`);
  }

  private lerChave(motor: string): string | null {
    try {
      const chave = readFileSync(this.arquivoDaChave(motor), 'utf8').trim();
      return chave === '' ? null : chave;
    } catch {
      return null;
    }
  }

  private chaveGuardada(motor: string): boolean {
    if (motor === MOTOR_CODEX) return codexComLoginPorChave(path.join(this.casaDoCodex(), 'auth.json'));
    return VARIAVEL_DA_CHAVE[motor] !== undefined && this.lerChave(motor) !== null;
  }

  private casaDoCodex(): string {
    return path.join(this.opcoes.pasta, 'codex');
  }

  /** Confere só se o login da conta existe, sem ler a credencial. */
  private assinatura(motor: string): AcessoDoMotor['assinatura'] {
    const ambiente = this.opcoes.ambientes[motor] ?? {};
    const casa = ambiente.HOME ?? ambiente.USERPROFILE;
    if (motor === MOTOR_PADRAO) {
      // No macOS o Claude Code guarda o login nas Chaves, que o servidor não consulta.
      if (!casa || process.platform === 'darwin') return 'desconhecida';
      return existsSync(path.join(ambiente.CLAUDE_CONFIG_DIR ?? path.join(casa, '.claude'), '.credentials.json')) ? 'conectada' : 'ausente';
    }
    if (motor === MOTOR_CODEX) {
      const pasta = ambiente.CODEX_HOME ?? (casa ? path.join(casa, '.codex') : undefined);
      return pasta === undefined ? 'desconhecida' : codexComLoginDaConta(path.join(pasta, 'auth.json'));
    }
    return 'desconhecida';
  }

  /** O login por chave do Codex, gravado pelo próprio Codex na pasta do modo chave. A chave vai pela entrada padrão. */
  private async loginPorChaveDoCodex(chave: string): Promise<boolean> {
    const casa = this.casaDoCodex();
    mkdirSync(casa, { recursive: true, mode: 0o700 });
    const ambiente = ajustarAmbiente(this.opcoes.ambientes[MOTOR_CODEX] ?? {}, {
      definir: { CODEX_HOME: casa }, tirar: VARIAVEIS_DE_CHAVE_DO_CODEX,
    });
    const saiu = await new Promise<boolean>((resolver) => {
      const filho = spawn(this.opcoes.codex.binario, [...(this.opcoes.codex.prefixo ?? []), 'login', '--with-api-key'], {
        cwd: casa,
        env: ambiente,
        stdio: ['pipe', 'ignore', 'ignore'],
        windowsHide: true,
      });
      const relogio = setTimeout(() => filho.kill(), PRAZO_DO_LOGIN_MS);
      filho.on('error', () => {
        clearTimeout(relogio);
        resolver(false);
      });
      filho.on('close', (codigo) => {
        clearTimeout(relogio);
        resolver(codigo === 0);
      });
      filho.stdin.on('error', () => {});
      filho.stdin.end(chave);
    });
    return saiu && codexComLoginPorChave(path.join(casa, 'auth.json'));
  }
}

/** Grava num provisório e troca de nome: quem lê nunca vê um arquivo pela metade. Só o dono lê. */
function gravarSoParaODono(arquivo: string, conteudo: string): void {
  const provisorio = `${arquivo}.${process.pid}.parcial`;
  try {
    writeFileSync(provisorio, conteudo, { mode: 0o600 });
    renameSync(provisorio, arquivo);
  } finally {
    rmSync(provisorio, { force: true });
  }
}

function lerJson(arquivo: string): Record<string, unknown> | 'ausente' | 'ilegivel' {
  try {
    if (!lstatSync(arquivo).isFile()) return 'ilegivel';
  } catch {
    return 'ausente';
  }
  try {
    const dados = JSON.parse(readFileSync(arquivo, 'utf8')) as unknown;
    return typeof dados === 'object' && dados !== null && !Array.isArray(dados) ? (dados as Record<string, unknown>) : 'ilegivel';
  } catch {
    return 'ilegivel';
  }
}

/** O Codex está logado pela conta (os tokens do ChatGPT) nesta pasta. */
function codexComLoginDaConta(arquivo: string): AcessoDoMotor['assinatura'] {
  const dados = lerJson(arquivo);
  if (dados === 'ausente') return 'ausente';
  if (dados === 'ilegivel') return 'desconhecida';
  return typeof dados.tokens === 'object' && dados.tokens !== null ? 'conectada' : 'ausente';
}

/** O Codex está logado por chave nesta pasta. */
function codexComLoginPorChave(arquivo: string): boolean {
  const dados = lerJson(arquivo);
  return typeof dados === 'object' && dados.auth_mode === 'apikey';
}
