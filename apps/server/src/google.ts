import { createHash, randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  ESPERA_APROVACAO_MS,
  LIMITES,
  OPERACOES_GOOGLE,
  SERVICOS_GOOGLE,
  type AprovacaoGoogle,
  type ConclusaoOAuthGoogle,
  type DesconexaoGoogle,
  type EstadoServicoGoogle,
  type InicioOAuthGoogle,
  type IntegracaoGoogle,
  type OperacaoGoogle,
  type ParametroGoogle,
  type PermissaoGoogleDoBot,
  type RespostaInicioOAuthGoogle,
  type ResultadoOperacaoGoogle,
  type ServicoGoogle,
} from '@awikabot/core';
import { emTransacao, type Banco } from './banco';
import { novoId } from './ids';

/**
 * Plano de controle e conector isolado dos serviços do Google (Gmail, Agenda, Drive, Docs, Slides e
 * Sheets). Segue as fronteiras de `docs/cofre-integracoes.md` e do `PLANO.md`:
 *
 * - Credenciais OAuth (`access_token` / `refresh_token`) moram apenas em
 *   `<AWIKA_DADOS>/acessos/google/tokens.json` (0600), fora do banco, fora dos backups, fora de
 *   prompts/memória/logs e fora dos contêineres dos motores.
 * - Permissões de leitura e escrita são separadas por serviço e por bot, nascem desligadas e nunca
 *   são herdadas em delegação ou por outros bots.
 * - O consentimento parcial do Google é respeitado: o acesso efetivo é a interseção entre os
 *   escopos realmente concedidos pelo Google e as permissões ativadas para o bot.
 * - Toda operação de escrita / ação externa exige aprovação explícita de um aparelho pareado,
 *   vinculada ao bot, à versão da conexão, ao serviço, à operação e ao destino, consumida uma vez.
 * - Ao desconectar (ou após restaurar um backup sem `acessos/`), o uso é bloqueado imediatamente.
 */

interface DefinicaoServicoGoogle {
  servico: ServicoGoogle;
  nome: string;
  escopoLeitura: string;
  escopoEscrita: string;
  descricaoLeitura: string;
  descricaoEscrita: string;
}

export const CATALOGO_SERVICOS_GOOGLE: readonly DefinicaoServicoGoogle[] = [
  {
    servico: 'gmail',
    nome: 'Gmail',
    escopoLeitura: 'https://www.googleapis.com/auth/gmail.readonly',
    escopoEscrita: 'https://www.googleapis.com/auth/gmail.send',
    descricaoLeitura: 'Ler assuntos e mensagens de e-mail para consulta.',
    descricaoEscrita: 'Enviar e-mails (sempre com aprovação prévia na tela).',
  },
  {
    servico: 'calendar',
    nome: 'Google Agenda',
    escopoLeitura: 'https://www.googleapis.com/auth/calendar.readonly',
    escopoEscrita: 'https://www.googleapis.com/auth/calendar.events',
    descricaoLeitura: 'Consultar eventos e horários da agenda.',
    descricaoEscrita: 'Criar ou alterar eventos na agenda (sempre com aprovação prévia).',
  },
  {
    servico: 'drive',
    nome: 'Google Drive',
    escopoLeitura: 'https://www.googleapis.com/auth/drive.readonly',
    escopoEscrita: 'https://www.googleapis.com/auth/drive.file',
    descricaoLeitura: 'Listar e consultar arquivos no Google Drive.',
    descricaoEscrita: 'Criar ou compartilhar arquivos autorizados (sempre com aprovação prévia).',
  },
  {
    servico: 'docs',
    nome: 'Documentos',
    escopoLeitura: 'https://www.googleapis.com/auth/documents.readonly',
    escopoEscrita: 'https://www.googleapis.com/auth/documents',
    descricaoLeitura: 'Ler o conteúdo de documentos do Google Docs.',
    descricaoEscrita: 'Editar documentos do Google Docs (sempre com aprovação prévia).',
  },
  {
    servico: 'slides',
    nome: 'Apresentações',
    escopoLeitura: 'https://www.googleapis.com/auth/presentations.readonly',
    escopoEscrita: 'https://www.googleapis.com/auth/presentations',
    descricaoLeitura: 'Ler slides de apresentações do Google Slides.',
    descricaoEscrita: 'Editar apresentações do Google Slides (sempre com aprovação prévia).',
  },
  {
    servico: 'sheets',
    nome: 'Planilhas',
    escopoLeitura: 'https://www.googleapis.com/auth/spreadsheets.readonly',
    escopoEscrita: 'https://www.googleapis.com/auth/spreadsheets',
    descricaoLeitura: 'Ler células e abas de planilhas do Google Sheets.',
    descricaoEscrita: 'Alterar dados em planilhas do Google Sheets (sempre com aprovação prévia).',
  },
];

const ESCOPOS_CONHECIDOS = new Set(
  CATALOGO_SERVICOS_GOOGLE.flatMap((item) => [item.escopoLeitura, item.escopoEscrita]),
);

const VALIDADE_ESTADO_OAUTH_MS = 10 * 60_000;
const MAX_ESTADOS_OAUTH = 20;
const FOLGA_RENOVACAO_TOKEN_MS = 30_000;
const PRAZO_REDE_MS = 15_000;

interface TokensGoogle {
  accessToken: string;
  refreshToken: string | null;
  expiraEm: number;
}

interface EstadoOAuthPendente {
  verificadorPkce: string;
  redirectUri: string;
  escoposSolicitados: string[];
  expiraEm: number;
}

interface LinhaConexao {
  versao_conexao: number;
  conectada: number;
  conta_rotulo: string | null;
  escopos_concedidos: string;
  conectada_em: number | null;
}

interface LinhaPermissao {
  servico: ServicoGoogle;
  leitura: number;
  escrita: number;
}

interface LinhaAprovacaoGoogle {
  id: string;
  bot_id: string;
  versao_conexao: number;
  servico: ServicoGoogle;
  operacao: string;
  destino: string;
  resumo: string;
  estado: AprovacaoGoogle['estado'];
  criada_em: number;
  expira_em: number;
  resolvida_em: number | null;
}

export interface PedidoConectorGoogle {
  servico: ServicoGoogle;
  modo: 'leitura' | 'escrita';
  operacao: string;
  destino: string;
  parametros: readonly ParametroGoogle[];
  accessToken: string;
}

export interface ConectorGoogle {
  executar(pedido: PedidoConectorGoogle): Promise<{ resumo: string }>;
}

export interface OpcoesIntegracaoGoogle {
  banco: Banco;
  /** `<AWIKA_DADOS>/acessos/google`. Nunca entra no banco nem no backup. */
  pastaCredenciais: string;
  clientId?: string | null;
  clientSecret?: string | null;
  endpointAutorizacao?: string;
  endpointToken?: string;
  endpointRevogacao?: string;
  conector?: ConectorGoogle;
  fetchFn?: typeof fetch;
  agora?: () => number;
}

export type ErroIntegracaoGoogle =
  | 'oauth_nao_configurado'
  | 'redirect_invalido'
  | 'estado_oauth_invalido'
  | 'troca_oauth_falhou'
  | 'conta_desconectada'
  | 'escopo_google_insuficiente'
  | 'permissao_negada'
  | 'operacao_invalida'
  | 'resumo_obrigatorio'
  | 'aprovacao_invalida'
  | 'token_google_invalido'
  | 'provedor_indisponivel'
  | 'resposta_insegura';

function gravarJsonPrivado(arquivo: string, conteudo: unknown): void {
  const pasta = path.dirname(arquivo);
  mkdirSync(pasta, { recursive: true, mode: 0o700 });
  const provisorio = `${arquivo}.${process.pid}.${randomBytes(4).toString('hex')}.tmp`;
  writeFileSync(provisorio, JSON.stringify(conteudo), { mode: 0o600, encoding: 'utf8' });
  renameSync(provisorio, arquivo);
}

function redirectPermitido(uri: string): boolean {
  try {
    const parsed = new URL(uri);
    if (parsed.username !== '' || parsed.password !== '') return false;
    if (parsed.protocol === 'https:') return true;
    return parsed.protocol === 'http:' && ['127.0.0.1', 'localhost', '[::1]'].includes(parsed.hostname);
  } catch {
    return false;
  }
}

function base64Url(buf: Buffer): string {
  return buf.toString('base64').replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '');
}

function aprovacaoParaContrato(linha: LinhaAprovacaoGoogle): AprovacaoGoogle {
  return {
    id: linha.id,
    botId: linha.bot_id,
    versaoConexao: linha.versao_conexao,
    servico: linha.servico,
    operacao: linha.operacao,
    destino: linha.destino,
    resumo: linha.resumo,
    estado: linha.estado,
    criadaEm: linha.criada_em,
    expiraEm: linha.expira_em,
    resolvidaEm: linha.resolvida_em,
  };
}

function operacaoValida(servico: ServicoGoogle, modo: 'leitura' | 'escrita', operacao: string): boolean {
  const permitidas: readonly string[] = OPERACOES_GOOGLE[servico][modo];
  return permitidas.includes(operacao);
}

/**
 * Impede que qualquer trecho do token de acesso/renovação vaze para o bot, histórico ou logs caso o
 * provedor devolva um erro ou corpo inesperado.
 */
function sanitizarResumo(resumo: string, segredos: readonly (string | null | undefined)[]): string | null {
  const limpo = resumo.trim();
  if (!limpo) return null;
  for (const segredo of segredos) {
    if (segredo && segredo.length >= 8 && limpo.includes(segredo)) return null;
  }
  return limpo.length > LIMITES.resumoAprovacao ? `${limpo.slice(0, LIMITES.resumoAprovacao - 1)}…` : limpo;
}

class ErroParametroGoogle extends Error {
  constructor(motivo: string) {
    super(motivo);
    this.name = 'ErroParametroGoogle';
  }
}

function semQuebraDeLinha(valor: string): boolean {
  return !/[\r\n\0]/.test(valor);
}

function emailSimples(valor: string): boolean {
  return valor.length <= 254 && semQuebraDeLinha(valor) && /^[^\s@<>",;]+@[^\s@<>",;]+\.[^\s@<>",;]+$/.test(valor);
}

function idSeguro(valor: string): boolean {
  return valor.length >= 1 && valor.length <= 200 && !valor.includes('..') && /^[A-Za-z0-9._:@+-]+$/.test(valor);
}

function isoDataHora(valor: string): boolean {
  return (
    semQuebraDeLinha(valor) &&
    /^\d{4}-\d{2}-\d{2}(T\d{2}:\d{2}(:\d{2}(\.\d{1,3})?)?(Z|[+-]\d{2}:\d{2}))?$/.test(valor)
  );
}

function campoDataAgenda(valor: string): { date: string } | { dateTime: string } {
  return valor.length === 10 ? { date: valor } : { dateTime: valor };
}

function faixaSheetsValida(valor: string): boolean {
  return valor.length >= 1 && valor.length <= 100 && !valor.includes('..') && /^[A-Za-z0-9_ '!:$]+$/.test(valor);
}

function lerValoresSheets(bruto: string): (string | number | boolean)[][] {
  const texto = bruto.trim();
  if (!texto) throw new ErroParametroGoogle('valores_vazios');
  if (texto.startsWith('[')) {
    let parsed: unknown;
    try {
      parsed = JSON.parse(texto);
    } catch {
      throw new ErroParametroGoogle('valores_json_invalido');
    }
    if (!Array.isArray(parsed) || parsed.length === 0 || parsed.length > 50) {
      throw new ErroParametroGoogle('valores_dimensao_invalida');
    }
    const matriz: (string | number | boolean)[][] = [];
    for (const linha of parsed) {
      if (!Array.isArray(linha) || linha.length === 0 || linha.length > 20) {
        throw new ErroParametroGoogle('valores_linha_invalida');
      }
      const celulas: (string | number | boolean)[] = [];
      for (const celula of linha) {
        if (typeof celula === 'string') {
          if (celula.length > 500 || celula.includes('\0')) throw new ErroParametroGoogle('celula_invalida');
          celulas.push(celula);
        } else if (typeof celula === 'number' && Number.isFinite(celula)) {
          celulas.push(celula);
        } else if (typeof celula === 'boolean') {
          celulas.push(celula);
        } else {
          throw new ErroParametroGoogle('celula_invalida');
        }
      }
      matriz.push(celulas);
    }
    return matriz;
  }
  if (texto.length > 500 || texto.includes('\0')) throw new ErroParametroGoogle('valores_invalidos');
  return [[texto]];
}

const PAPEIS_DRIVE = new Set(['reader', 'commenter', 'writer']);

/**
 * Conector padrão para as APIs oficiais do Google (leitura e escrita tipada).
 * Fixa todos os destinos em `googleapis.com`, proíbe redirecionamentos, limita o corpo
 * recebido e devolve apenas resumos fechados.
 */
function criarConectorPadrao(fetchFn: typeof fetch): ConectorGoogle {
  const chamarJson = async (
    metodo: 'GET' | 'POST' | 'PATCH' | 'PUT',
    url: string,
    accessToken: string,
    corpo?: unknown,
  ): Promise<Record<string, unknown>> => {
    const cabecalhos: Record<string, string> = {
      Authorization: `Bearer ${accessToken}`,
      Accept: 'application/json',
    };
    const opcoes: RequestInit = {
      method: metodo,
      headers: cabecalhos,
      redirect: 'error',
      signal: AbortSignal.timeout(PRAZO_REDE_MS),
    };
    if (corpo !== undefined) {
      cabecalhos['Content-Type'] = 'application/json';
      opcoes.body = JSON.stringify(corpo);
    }
    const resposta = await fetchFn(url, opcoes);
    if (!resposta.ok) throw new Error(`HTTP ${resposta.status}`);
    const texto = await resposta.text();
    if (texto.length > 65_536) throw new Error('resposta_grande');
    if (texto.trim() === '') return {};
    return JSON.parse(texto) as Record<string, unknown>;
  };

  return {
    async executar(pedido) {
      const { servico, modo, operacao, destino, parametros, accessToken } = pedido;
      const params = new Map(parametros.map((p) => [p.chave.trim(), p.valor]));
      const exigir = (chave: string, max: number, linhaUnica = false): string => {
        const valor = params.get(chave)?.trim() ?? '';
        if (!valor || valor.length > max || valor.includes('\0') || (linhaUnica && !semQuebraDeLinha(valor))) {
          throw new ErroParametroGoogle(`parametro_invalido:${chave}`);
        }
        return valor;
      };

      if (modo === 'leitura') {
        if (servico === 'calendar' && operacao === 'listar_eventos') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const dados = await chamarJson(
            'GET',
            `https://www.googleapis.com/calendar/v3/calendars/${encodeURIComponent(destino)}/events?maxResults=10&singleEvents=true`,
            accessToken,
          );
          const total = Array.isArray(dados.items) ? dados.items.length : 0;
          return { resumo: `Google Agenda: ${total} evento(s) listado(s) no calendário selecionado.` };
        }
        if (servico === 'gmail' && operacao === 'listar') {
          const dados = await chamarJson(
            'GET',
            `https://gmail.googleapis.com/gmail/v1/users/me/messages?maxResults=10&q=${encodeURIComponent(destino)}`,
            accessToken,
          );
          const total = Array.isArray(dados.messages) ? dados.messages.length : 0;
          return { resumo: `Gmail: ${total} mensagem(ns) encontrada(s) na consulta.` };
        }
        if (servico === 'drive' && operacao === 'listar') {
          const dados = await chamarJson(
            'GET',
            `https://www.googleapis.com/drive/v3/files?pageSize=10&fields=files(id,name,mimeType)`,
            accessToken,
          );
          const total = Array.isArray(dados.files) ? dados.files.length : 0;
          return { resumo: `Google Drive: ${total} arquivo(s) listado(s).` };
        }
        if (servico === 'docs' && operacao === 'ler') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const dados = await chamarJson(
            'GET',
            `https://docs.googleapis.com/v1/documents/${encodeURIComponent(destino)}?fields=title`,
            accessToken,
          );
          const titulo = typeof dados.title === 'string' && dados.title ? dados.title.slice(0, 80) : 'sem título';
          return { resumo: `Google Docs: documento "${titulo}" consultado.` };
        }
        if (servico === 'slides' && operacao === 'ler') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const dados = await chamarJson(
            'GET',
            `https://slides.googleapis.com/v1/presentations/${encodeURIComponent(destino)}?fields=title`,
            accessToken,
          );
          const titulo = typeof dados.title === 'string' && dados.title ? dados.title.slice(0, 80) : 'sem título';
          return { resumo: `Google Slides: apresentação "${titulo}" consultada.` };
        }
        if (servico === 'sheets' && operacao === 'ler') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const dados = await chamarJson(
            'GET',
            `https://sheets.googleapis.com/v4/spreadsheets/${encodeURIComponent(destino)}?fields=properties.title`,
            accessToken,
          );
          const props = dados.properties as { title?: unknown } | undefined;
          const titulo = typeof props?.title === 'string' && props.title ? props.title.slice(0, 80) : 'sem título';
          return { resumo: `Google Sheets: planilha "${titulo}" consultada.` };
        }
      }

      if (modo === 'escrita') {
        if (servico === 'gmail' && operacao === 'enviar') {
          if (!emailSimples(destino)) throw new ErroParametroGoogle('destino_email_invalido');
          const assunto = exigir('assunto', 200, true);
          const corpo = exigir('corpo', 4000, false);
          const assuntoCodificado = `=?UTF-8?B?${Buffer.from(assunto, 'utf8').toString('base64')}?=`;
          const mime = `To: ${destino}\r\nSubject: ${assuntoCodificado}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset="UTF-8"\r\n\r\n${corpo}`;
          await chamarJson('POST', 'https://gmail.googleapis.com/gmail/v1/users/me/messages/send', accessToken, {
            raw: base64Url(Buffer.from(mime, 'utf8')),
          });
          return { resumo: `Gmail: mensagem enviada para ${destino}.` };
        }
        if (servico === 'calendar' && operacao === 'criar_evento') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const titulo = exigir('titulo', 200, true);
          const inicio = exigir('inicio', 40, true);
          const fim = exigir('fim', 40, true);
          if (!isoDataHora(inicio) || !isoDataHora(fim)) throw new ErroParametroGoogle('data_invalida');
          const descricao = params.get('descricao')?.trim();
          if (descricao && (descricao.length > 2000 || descricao.includes('\0'))) {
            throw new ErroParametroGoogle('descricao_invalida');
          }
          const evento: Record<string, unknown> = {
            summary: titulo,
            start: campoDataAgenda(inicio),
            end: campoDataAgenda(fim),
          };
          if (descricao) evento.description = descricao;
          await chamarJson(
            'POST',
            `https://www.googleapis.com/calendar/v3/calendars/${encodeURIComponent(destino)}/events`,
            accessToken,
            evento,
          );
          return { resumo: `Google Agenda: evento "${titulo.slice(0, 80)}" criado.` };
        }
        if (servico === 'calendar' && operacao === 'editar_evento') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const eventoId = exigir('eventoId', 200, true);
          if (!idSeguro(eventoId)) throw new ErroParametroGoogle('evento_invalido');
          const patch: Record<string, unknown> = {};
          const titulo = params.get('titulo')?.trim();
          if (titulo) {
            if (titulo.length > 200 || !semQuebraDeLinha(titulo)) throw new ErroParametroGoogle('titulo_invalido');
            patch.summary = titulo;
          }
          const inicio = params.get('inicio')?.trim();
          if (inicio) {
            if (!isoDataHora(inicio)) throw new ErroParametroGoogle('inicio_invalido');
            patch.start = campoDataAgenda(inicio);
          }
          const fim = params.get('fim')?.trim();
          if (fim) {
            if (!isoDataHora(fim)) throw new ErroParametroGoogle('fim_invalido');
            patch.end = campoDataAgenda(fim);
          }
          const descricao = params.get('descricao')?.trim();
          if (descricao !== undefined && params.has('descricao')) {
            if (descricao.length > 2000 || descricao.includes('\0')) throw new ErroParametroGoogle('descricao_invalida');
            patch.description = descricao;
          }
          if (Object.keys(patch).length === 0) throw new ErroParametroGoogle('patch_vazio');
          await chamarJson(
            'PATCH',
            `https://www.googleapis.com/calendar/v3/calendars/${encodeURIComponent(destino)}/events/${encodeURIComponent(eventoId)}`,
            accessToken,
            patch,
          );
          return { resumo: 'Google Agenda: evento atualizado.' };
        }
        if (servico === 'drive' && operacao === 'compartilhar') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const email = exigir('email', 254, true);
          if (!emailSimples(email)) throw new ErroParametroGoogle('email_invalido');
          const papel = exigir('papel', 20, true);
          if (!PAPEIS_DRIVE.has(papel)) throw new ErroParametroGoogle('papel_invalido');
          await chamarJson(
            'POST',
            `https://www.googleapis.com/drive/v3/files/${encodeURIComponent(destino)}/permissions`,
            accessToken,
            { type: 'user', role: papel, emailAddress: email },
          );
          return { resumo: `Google Drive: permissão (${papel}) concedida a ${email}.` };
        }
        if (servico === 'docs' && operacao === 'editar') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const texto = exigir('texto', 4000, false);
          await chamarJson(
            'POST',
            `https://docs.googleapis.com/v1/documents/${encodeURIComponent(destino)}:batchUpdate`,
            accessToken,
            { requests: [{ insertText: { endOfSegmentLocation: {}, text: texto } }] },
          );
          return { resumo: 'Google Docs: trecho inserido no documento.' };
        }
        if (servico === 'slides' && operacao === 'editar') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const objetoId = exigir('objetoId', 200, true);
          if (!idSeguro(objetoId)) throw new ErroParametroGoogle('objeto_invalido');
          const texto = exigir('texto', 4000, false);
          await chamarJson(
            'POST',
            `https://slides.googleapis.com/v1/presentations/${encodeURIComponent(destino)}:batchUpdate`,
            accessToken,
            { requests: [{ insertText: { objectId: objetoId, text: texto } }] },
          );
          return { resumo: 'Google Slides: texto inserido na apresentação.' };
        }
        if (servico === 'sheets' && operacao === 'editar') {
          if (!idSeguro(destino)) throw new ErroParametroGoogle('destino_invalido');
          const faixa = exigir('faixa', 100, true);
          if (!faixaSheetsValida(faixa)) throw new ErroParametroGoogle('faixa_invalida');
          const valores = lerValoresSheets(exigir('valores', 4000, false));
          await chamarJson(
            'PUT',
            `https://sheets.googleapis.com/v4/spreadsheets/${encodeURIComponent(destino)}/values/${encodeURIComponent(faixa)}?valueInputOption=USER_ENTERED`,
            accessToken,
            { range: faixa, majorDimension: 'ROWS', values: valores },
          );
          return { resumo: `Google Sheets: faixa "${faixa.slice(0, 40)}" atualizada (${valores.length} linha(s)).` };
        }
      }

      throw new Error('operacao_remota_nao_habilitada');
    },
  };
}

/** Lê os serviços Google ativos (leitura ou escrita) de um bot. */
export function servicosAtivosDoBot(banco: Banco, botId: string): ServicoGoogle[] {
  const linhas = banco
    .prepare('SELECT servico FROM bot_permissoes_google WHERE bot_id = ? AND (leitura = 1 OR escrita = 1)')
    .all(botId) as { servico: ServicoGoogle }[];
  const ativos = new Set(linhas.map((l) => l.servico));
  return SERVICOS_GOOGLE.filter((s) => ativos.has(s));
}

/** Lê os serviços Google ativos para todos os bots numa única consulta. */
export function mapaServicosAtivosDosBots(banco: Banco): Map<string, ServicoGoogle[]> {
  const linhas = banco
    .prepare('SELECT bot_id, servico FROM bot_permissoes_google WHERE leitura = 1 OR escrita = 1')
    .all() as { bot_id: string; servico: ServicoGoogle }[];
  const porBot = new Map<string, Set<ServicoGoogle>>();
  for (const linha of linhas) {
    let conjunto = porBot.get(linha.bot_id);
    if (!conjunto) {
      conjunto = new Set();
      porBot.set(linha.bot_id, conjunto);
    }
    conjunto.add(linha.servico);
  }
  const resultado = new Map<string, ServicoGoogle[]>();
  for (const [botId, conjunto] of porBot) {
    resultado.set(
      botId,
      SERVICOS_GOOGLE.filter((s) => conjunto.has(s)),
    );
  }
  return resultado;
}

export class GestorIntegracaoGoogle {
  private readonly banco: Banco;
  private readonly arquivoTokens: string;
  private readonly clientId: string | null;
  private readonly clientSecret: string | null;
  private readonly endpointAutorizacao: string;
  private readonly endpointToken: string;
  private readonly endpointRevogacao: string;
  private readonly conector: ConectorGoogle;
  private readonly fetchFn: typeof fetch;
  private readonly agora: () => number;
  private readonly estadosOAuth = new Map<string, EstadoOAuthPendente>();
  private readonly esperas = new Map<
    string,
    { resolver: (estado: 'aprovada' | 'negada' | 'expirada') => void; relogio: NodeJS.Timeout }
  >();

  constructor(opcoes: OpcoesIntegracaoGoogle) {
    this.banco = opcoes.banco;
    this.arquivoTokens = path.join(opcoes.pastaCredenciais, 'tokens.json');
    this.clientId = opcoes.clientId?.trim() || null;
    this.clientSecret = opcoes.clientSecret?.trim() || null;
    this.endpointAutorizacao = opcoes.endpointAutorizacao ?? 'https://accounts.google.com/o/oauth2/v2/auth';
    this.endpointToken = opcoes.endpointToken ?? 'https://oauth2.googleapis.com/token';
    this.endpointRevogacao = opcoes.endpointRevogacao ?? 'https://oauth2.googleapis.com/revoke';
    this.fetchFn = opcoes.fetchFn ?? fetch;
    this.conector = opcoes.conector ?? criarConectorPadrao(this.fetchFn);
    this.agora = opcoes.agora ?? Date.now;
  }

  private lerTokens(): TokensGoogle | null {
    if (!existsSync(this.arquivoTokens)) return null;
    try {
      const bruto = JSON.parse(readFileSync(this.arquivoTokens, 'utf8')) as Record<string, unknown>;
      if (typeof bruto.accessToken !== 'string' || bruto.accessToken.length < 4) return null;
      if (bruto.refreshToken !== null && typeof bruto.refreshToken !== 'string') return null;
      if (typeof bruto.expiraEm !== 'number' || !Number.isFinite(bruto.expiraEm)) return null;
      return { accessToken: bruto.accessToken, refreshToken: bruto.refreshToken, expiraEm: bruto.expiraEm };
    } catch {
      return null;
    }
  }

  private lerLinhaConexao(): LinhaConexao | null {
    return (
      (this.banco
        .prepare('SELECT versao_conexao, conectada, conta_rotulo, escopos_concedidos, conectada_em FROM integracao_google WHERE id = 1')
        .get() as LinhaConexao | undefined) ?? null
    );
  }

  private escoposConcedidos(linha: LinhaConexao | null, temTokens: boolean): Set<string> {
    if (!linha || linha.conectada !== 1 || !temTokens) return new Set();
    try {
      const lista = JSON.parse(linha.escopos_concedidos) as unknown;
      if (!Array.isArray(lista)) return new Set();
      return new Set(lista.filter((item): item is string => typeof item === 'string' && ESCOPOS_CONHECIDOS.has(item)));
    } catch {
      return new Set();
    }
  }

  /** Estado atual da integração Google (`GET /v1/integracoes/google`). Nunca expõe tokens. */
  estado(): IntegracaoGoogle {
    const linha = this.lerLinhaConexao();
    const temTokens = this.lerTokens() !== null;
    const conectada = linha !== null && linha.conectada === 1 && temTokens;
    const concedidos = this.escoposConcedidos(linha, temTokens);

    const servicos: EstadoServicoGoogle[] = CATALOGO_SERVICOS_GOOGLE.map((item) => {
      const escritaConcedida = concedidos.has(item.escopoEscrita);
      // No OAuth do Google, alguns escopos de escrita (ex.: calendar.events, documents) também cobrem leitura do mesmo recurso;
      // aqui mantemos o que foi explicitamente concedido para leitura ou escrita conforme o consentimento recebido.
      const leituraConcedida = concedidos.has(item.escopoLeitura);
      return {
        servico: item.servico,
        nome: item.nome,
        leituraConcedida,
        escritaConcedida,
        escopoLeitura: item.escopoLeitura,
        escopoEscrita: item.escopoEscrita,
        descricaoLeitura: item.descricaoLeitura,
        descricaoEscrita: item.descricaoEscrita,
      };
    });

    const servicosConectados = servicos.filter((s) => s.leituraConcedida || s.escritaConcedida).length;
    return {
      conectada,
      oauthConfigurado: this.clientId !== null,
      versaoConexao: linha?.versao_conexao ?? 0,
      contaRotulo: conectada ? (linha?.conta_rotulo ?? null) : null,
      conectadaEm: conectada ? (linha?.conectada_em ?? null) : null,
      servicosConectados,
      servicos,
    };
  }

  /** Gera URL OAuth 2.0 com PKCE (S256) e estado CSRF de uso único. */
  iniciarOAuth(entrada: InicioOAuthGoogle): { ok: true; dados: RespostaInicioOAuthGoogle } | { ok: false; erro: ErroIntegracaoGoogle } {
    if (!this.clientId) return { ok: false, erro: 'oauth_nao_configurado' };
    if (!redirectPermitido(entrada.redirectUri)) return { ok: false, erro: 'redirect_invalido' };

    const agora = this.agora();
    for (const [chave, pendente] of this.estadosOAuth) {
      if (pendente.expiraEm <= agora) this.estadosOAuth.delete(chave);
    }
    if (this.estadosOAuth.size >= MAX_ESTADOS_OAUTH) {
      const maisAntigo = this.estadosOAuth.keys().next().value;
      if (maisAntigo) this.estadosOAuth.delete(maisAntigo);
    }

    const pedidoPorServico = new Map(entrada.servicos.map((s) => [s.servico, s]));
    const escoposSolicitados: string[] = [];
    for (const item of CATALOGO_SERVICOS_GOOGLE) {
      const escolhido = pedidoPorServico.get(item.servico);
      if (!escolhido) continue;
      if (escolhido.leitura) escoposSolicitados.push(item.escopoLeitura);
      if (escolhido.escrita) escoposSolicitados.push(item.escopoEscrita);
    }

    const estado = randomBytes(16).toString('hex');
    const verificadorPkce = base64Url(randomBytes(32));
    const desafioPkce = base64Url(createHash('sha256').update(verificadorPkce).digest());
    const expiraEm = agora + VALIDADE_ESTADO_OAUTH_MS;

    this.estadosOAuth.set(estado, {
      verificadorPkce,
      redirectUri: entrada.redirectUri,
      escoposSolicitados,
      expiraEm,
    });

    const url = new URL(this.endpointAutorizacao);
    url.searchParams.set('client_id', this.clientId);
    url.searchParams.set('redirect_uri', entrada.redirectUri);
    url.searchParams.set('response_type', 'code');
    url.searchParams.set('scope', escoposSolicitados.join(' '));
    url.searchParams.set('state', estado);
    url.searchParams.set('code_challenge', desafioPkce);
    url.searchParams.set('code_challenge_method', 'S256');
    url.searchParams.set('access_type', 'offline');
    url.searchParams.set('prompt', 'consent');
    url.searchParams.set('include_granted_scopes', 'false');

    return {
      ok: true,
      dados: { urlAutorizacao: url.toString(), estado, escoposSolicitados, expiraEm },
    };
  }

  /**
   * Conclui o OAuth trocando o código de uso único por tokens, registrando apenas os escopos
   * realmente concedidos pelo Google (suporte a consentimento parcial).
   */
  async concluirOAuth(
    entrada: ConclusaoOAuthGoogle,
  ): Promise<{ ok: true; integracao: IntegracaoGoogle } | { ok: false; erro: ErroIntegracaoGoogle }> {
    if (!this.clientId) return { ok: false, erro: 'oauth_nao_configurado' };
    const pendente = this.estadosOAuth.get(entrada.estado);
    this.estadosOAuth.delete(entrada.estado);
    const agora = this.agora();
    if (!pendente || pendente.expiraEm <= agora) return { ok: false, erro: 'estado_oauth_invalido' };

    const corpo = new URLSearchParams({
      grant_type: 'authorization_code',
      code: entrada.codigo,
      client_id: this.clientId,
      redirect_uri: pendente.redirectUri,
      code_verifier: pendente.verificadorPkce,
    });
    if (this.clientSecret) corpo.set('client_secret', this.clientSecret);

    let dadosToken: Record<string, unknown>;
    try {
      const resposta = await this.fetchFn(this.endpointToken, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded', Accept: 'application/json' },
        body: corpo.toString(),
        redirect: 'error',
        signal: AbortSignal.timeout(PRAZO_REDE_MS),
      });
      if (!resposta.ok) return { ok: false, erro: 'troca_oauth_falhou' };
      dadosToken = (await resposta.json()) as Record<string, unknown>;
    } catch {
      return { ok: false, erro: 'troca_oauth_falhou' };
    }

    const accessToken = typeof dadosToken.access_token === 'string' ? dadosToken.access_token.trim() : '';
    const refreshToken = typeof dadosToken.refresh_token === 'string' && dadosToken.refresh_token.trim() !== '' ? dadosToken.refresh_token.trim() : null;
    const expiresIn = typeof dadosToken.expires_in === 'number' && dadosToken.expires_in > 0 ? dadosToken.expires_in : 3600;
    const scopeTexto = typeof dadosToken.scope === 'string' ? dadosToken.scope : '';
    const contaRotulo =
      typeof dadosToken.account_label === 'string' && dadosToken.account_label.trim() !== ''
        ? dadosToken.account_label.trim().slice(0, 120)
        : null;

    if (accessToken.length < 4) return { ok: false, erro: 'troca_oauth_falhou' };

    // Consentimento parcial: grava somente os escopos reconhecidos efetivamente retornados pelo Google.
    const concedidos = [...new Set(scopeTexto.split(/\s+/).filter((s) => ESCOPOS_CONHECIDOS.has(s)))];
    if (concedidos.length === 0) return { ok: false, erro: 'escopo_google_insuficiente' };

    gravarJsonPrivado(this.arquivoTokens, {
      accessToken,
      refreshToken,
      expiraEm: agora + expiresIn * 1000,
    } satisfies TokensGoogle);

    emTransacao(this.banco, () => {
      const atual = this.lerLinhaConexao();
      const novaVersao = (atual?.versao_conexao ?? 0) + 1;
      this.banco
        .prepare(
          `INSERT INTO integracao_google (id, versao_conexao, conectada, conta_rotulo, escopos_concedidos, conectada_em, atualizada_em)
           VALUES (1, ?, 1, ?, ?, ?, ?)
           ON CONFLICT (id) DO UPDATE SET
             versao_conexao = excluded.versao_conexao,
             conectada = 1,
             conta_rotulo = excluded.conta_rotulo,
             escopos_concedidos = excluded.escopos_concedidos,
             conectada_em = excluded.conectada_em,
             atualizada_em = excluded.atualizada_em`,
        )
        .run(novaVersao, contaRotulo, JSON.stringify(concedidos), agora, agora);
      // Concessões/aprovações anteriores a uma reconexão perdem validade imediatamente.
      this.banco
        .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = COALESCE(resolvida_em, ?) WHERE estado IN ('pendente', 'aprovada')")
        .run(agora);
    });

    return { ok: true, integracao: this.estado() };
  }

  /**
   * Desconecta a conta Google localmente na hora (apagando tokens e invalidando aprovações abertas)
   * e tenta revogar o token no Google em melhor esforço.
   */
  async desconectar(): Promise<DesconexaoGoogle> {
    const tokens = this.lerTokens();
    const agora = this.agora();
    rmSync(this.arquivoTokens, { force: true });

    const aprovacoesExpiradas = emTransacao(this.banco, () => {
      const atual = this.lerLinhaConexao();
      const novaVersao = (atual?.versao_conexao ?? 0) + 1;
      this.banco
        .prepare(
          `INSERT INTO integracao_google (id, versao_conexao, conectada, conta_rotulo, escopos_concedidos, conectada_em, atualizada_em)
           VALUES (1, ?, 0, NULL, '[]', NULL, ?)
           ON CONFLICT (id) DO UPDATE SET
             versao_conexao = excluded.versao_conexao,
             conectada = 0,
             conta_rotulo = NULL,
             escopos_concedidos = '[]',
             conectada_em = NULL,
             atualizada_em = excluded.atualizada_em`,
        )
        .run(novaVersao, agora);
      const resultado = this.banco
        .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = COALESCE(resolvida_em, ?) WHERE estado IN ('pendente', 'aprovada')")
        .run(agora);
      return Number(resultado.changes);
    });
    for (const id of [...this.esperas.keys()]) this.resolverEspera(id, 'expirada');

    let revogacaoRemota = false;
    const tokenParaRevogar = tokens?.refreshToken ?? tokens?.accessToken ?? null;
    if (tokenParaRevogar) {
      try {
        const resposta = await this.fetchFn(this.endpointRevogacao, {
          method: 'POST',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
          body: new URLSearchParams({ token: tokenParaRevogar }).toString(),
          redirect: 'error',
          signal: AbortSignal.timeout(PRAZO_REDE_MS),
        });
        revogacaoRemota = resposta.ok;
      } catch {
        revogacaoRemota = false;
      }
    }

    return { desconectada: true, revogacaoRemota, aprovacoesExpiradas };
  }

  /** Lê as permissões de todos os 6 serviços para um bot (padrão desligado). */
  permissoesDoBot(botId: string): PermissaoGoogleDoBot[] {
    const linhas = this.banco
      .prepare('SELECT servico, leitura, escrita FROM bot_permissoes_google WHERE bot_id = ?')
      .all(botId) as unknown as LinhaPermissao[];
    const mapa = new Map(linhas.map((l) => [l.servico, l]));
    return SERVICOS_GOOGLE.map((servico) => {
      const linha = mapa.get(servico);
      return { servico, leitura: linha?.leitura === 1, escrita: linha?.escrita === 1 };
    });
  }

  /** Atualiza as permissões de leitura/escrita por serviço de um bot. */
  atualizarPermissoesDoBot(botId: string, atualizacoes: readonly PermissaoGoogleDoBot[]): PermissaoGoogleDoBot[] | 'duplicado' {
    const vistos = new Set<ServicoGoogle>();
    for (const item of atualizacoes) {
      if (vistos.has(item.servico)) return 'duplicado';
      vistos.add(item.servico);
    }
    const agora = this.agora();
    emTransacao(this.banco, () => {
      const stmt = this.banco.prepare(
        `INSERT INTO bot_permissoes_google (bot_id, servico, leitura, escrita, atualizada_em)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (bot_id, servico) DO UPDATE SET
           leitura = excluded.leitura,
           escrita = excluded.escrita,
           atualizada_em = excluded.atualizada_em`,
      );
      for (const item of atualizacoes) {
        stmt.run(botId, item.servico, item.leitura ? 1 : 0, item.escrita ? 1 : 0, agora);
      }
    });
    return this.permissoesDoBot(botId);
  }

  /** Lista as aprovações externas pendentes (e não vencidas) de operações Google. */
  listarAprovacoesPendentes(): AprovacaoGoogle[] {
    const agora = this.agora();
    this.banco
      .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = ? WHERE estado = 'pendente' AND expira_em <= ?")
      .run(agora, agora);
    const linhas = this.banco
      .prepare("SELECT * FROM google_aprovacoes WHERE estado = 'pendente' ORDER BY criada_em, id")
      .all() as unknown as LinhaAprovacaoGoogle[];
    return linhas.map(aprovacaoParaContrato);
  }

  /** Decide (aprova ou nega) um pedido pendente de ação externa Google. Só aparelho pareado chama. */
  decidirAprovacao(id: string, decisao: 'aprovar' | 'negar', dispositivoId: string): AprovacaoGoogle | 'nao_encontrado' | 'ja_resolvida' {
    const estadoFinal = decisao === 'aprovar' ? 'aprovada' : 'negada';
    const agora = this.agora();
    const resultado = emTransacao(this.banco, () => {
      const linha = this.banco.prepare('SELECT * FROM google_aprovacoes WHERE id = ?').get(id) as LinhaAprovacaoGoogle | undefined;
      if (!linha) return 'nao_encontrado' as const;
      if (linha.estado !== 'pendente') return 'ja_resolvida' as const;
      if (linha.expira_em <= agora) {
        this.banco
          .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = ? WHERE id = ? AND estado = 'pendente'")
          .run(agora, id);
        return 'expirada_agora' as const;
      }
      const atual = this.lerLinhaConexao();
      if (!atual || atual.conectada !== 1 || atual.versao_conexao !== linha.versao_conexao || this.lerTokens() === null) {
        this.banco
          .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = ? WHERE id = ? AND estado = 'pendente'")
          .run(agora, id);
        return 'expirada_agora' as const;
      }
      this.banco
        .prepare("UPDATE google_aprovacoes SET estado = ?, resolvida_em = ?, resolvida_por = ? WHERE id = ? AND estado = 'pendente'")
        .run(estadoFinal, agora, dispositivoId, id);
      const atualizada = this.banco.prepare('SELECT * FROM google_aprovacoes WHERE id = ?').get(id) as unknown as LinhaAprovacaoGoogle;
      return aprovacaoParaContrato(atualizada);
    });
    if (resultado === 'expirada_agora') {
      this.resolverEspera(id, 'expirada');
      return 'ja_resolvida';
    }
    if (typeof resultado === 'object') {
      this.resolverEspera(id, resultado.estado === 'aprovada' ? 'aprovada' : 'negada');
    }
    return resultado;
  }

  /**
   * Aguarda a decisão humana (via aparelho pareado) de uma aprovação Google pendente, até `prazoMs`.
   * Se o prazo vencer, marca a linha no banco como `expirada` e devolve `'expirada'`.
   */
  aguardarDecisao(id: string, prazoMs = ESPERA_APROVACAO_MS): Promise<'aprovada' | 'negada' | 'expirada'> {
    const linha = this.banco.prepare('SELECT estado, expira_em FROM google_aprovacoes WHERE id = ?').get(id) as
      | { estado: AprovacaoGoogle['estado']; expira_em: number }
      | undefined;
    if (!linha) return Promise.resolve('expirada');
    if (linha.estado === 'aprovada') return Promise.resolve('aprovada');
    if (linha.estado === 'negada') return Promise.resolve('negada');
    if (linha.estado !== 'pendente') return Promise.resolve('expirada');

    const restante = Math.max(1, Math.min(prazoMs, linha.expira_em - this.agora()));
    return new Promise((resolve) => {
      const anterior = this.esperas.get(id);
      if (anterior) {
        clearTimeout(anterior.relogio);
        anterior.resolver('expirada');
      }
      const relogio = setTimeout(() => {
        if (this.banco.isOpen) {
          this.banco
            .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = ? WHERE id = ? AND estado = 'pendente'")
            .run(this.agora(), id);
        }
        this.resolverEspera(id, 'expirada');
      }, restante);
      relogio.unref?.();
      this.esperas.set(id, { resolver: resolve, relogio });
    });
  }

  /** Expira uma aprovação ainda pendente (ex.: turno encerrado durante a espera). */
  expirarAprovacaoPendente(id: string): AprovacaoGoogle | null {
    const agora = this.agora();
    const res = this.banco
      .prepare("UPDATE google_aprovacoes SET estado = 'expirada', resolvida_em = ? WHERE id = ? AND estado = 'pendente'")
      .run(agora, id);
    this.resolverEspera(id, 'expirada');
    if (Number(res.changes) !== 1) return null;
    const linha = this.banco.prepare('SELECT * FROM google_aprovacoes WHERE id = ?').get(id) as LinhaAprovacaoGoogle | undefined;
    return linha ? aprovacaoParaContrato(linha) : null;
  }

  /** Cancela todas as esperas em andamento (usado no encerramento do servidor). */
  encerrar(): void {
    for (const id of [...this.esperas.keys()]) this.resolverEspera(id, 'expirada');
  }

  private resolverEspera(id: string, estado: 'aprovada' | 'negada' | 'expirada'): void {
    const espera = this.esperas.get(id);
    if (!espera) return;
    this.esperas.delete(id);
    clearTimeout(espera.relogio);
    espera.resolver(estado);
  }

  private async obterAccessTokenValido(): Promise<TokensGoogle | null> {
    const tokens = this.lerTokens();
    if (!tokens) return null;
    const agora = this.agora();
    if (tokens.expiraEm > agora + FOLGA_RENOVACAO_TOKEN_MS) return tokens;
    if (!tokens.refreshToken || !this.clientId) return null;

    const corpo = new URLSearchParams({
      grant_type: 'refresh_token',
      refresh_token: tokens.refreshToken,
      client_id: this.clientId,
    });
    if (this.clientSecret) corpo.set('client_secret', this.clientSecret);

    try {
      const resposta = await this.fetchFn(this.endpointToken, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded', Accept: 'application/json' },
        body: corpo.toString(),
        redirect: 'error',
        signal: AbortSignal.timeout(PRAZO_REDE_MS),
      });
      if (!resposta.ok) return null;
      const dados = (await resposta.json()) as Record<string, unknown>;
      const novoAccess = typeof dados.access_token === 'string' ? dados.access_token.trim() : '';
      const novoRefresh =
        typeof dados.refresh_token === 'string' && dados.refresh_token.trim() !== '' ? dados.refresh_token.trim() : tokens.refreshToken;
      const expiresIn = typeof dados.expires_in === 'number' && dados.expires_in > 0 ? dados.expires_in : 3600;
      if (novoAccess.length < 4) return null;
      const atualizado: TokensGoogle = {
        accessToken: novoAccess,
        refreshToken: novoRefresh,
        expiraEm: agora + expiresIn * 1000,
      };
      gravarJsonPrivado(this.arquivoTokens, atualizado);
      return atualizado;
    } catch {
      return null;
    }
  }

  /**
   * Executa uma operação tipada Google para um bot específico, aplicando todas as fronteiras:
   * 1. Operação dentro do catálogo fechado;
   * 2. Conta conectada com tokens no disco (fora do banco/backup);
   * 3. Escopo efetivamente concedido pelo Google (consentimento parcial);
   * 4. Permissão explícita do bot (sem herança em delegação);
   * 5. Para escrita / ação externa: exige aprovação humana vinculada a (bot, versão, serviço,
   *    operação, destino) e consumida atomicamente uma única vez.
   */
  async executarOperacao(
    botId: string,
    pedido: OperacaoGoogle,
  ): Promise<{ ok: true; resultado: ResultadoOperacaoGoogle } | { ok: false; erro: ErroIntegracaoGoogle }> {
    if (!operacaoValida(pedido.servico, pedido.modo, pedido.operacao)) {
      return { ok: false, erro: 'operacao_invalida' };
    }

    const estadoAtual = this.estado();
    if (!estadoAtual.conectada) {
      return { ok: false, erro: 'conta_desconectada' };
    }

    const infoServico = estadoAtual.servicos.find((s) => s.servico === pedido.servico);
    const escopoOk = pedido.modo === 'leitura' ? infoServico?.leituraConcedida : infoServico?.escritaConcedida;
    if (!escopoOk) {
      return { ok: false, erro: 'escopo_google_insuficiente' };
    }

    const permissaoBot = this.permissoesDoBot(botId).find((p) => p.servico === pedido.servico);
    const permitidoNoBot = pedido.modo === 'leitura' ? permissaoBot?.leitura : permissaoBot?.escrita;
    if (!permitidoNoBot) {
      return { ok: false, erro: 'permissao_negada' };
    }

    const agora = this.agora();

    if (pedido.modo === 'escrita') {
      if (!pedido.aprovacaoId) {
        if (!pedido.resumoAcao) return { ok: false, erro: 'resumo_obrigatorio' };
        const id = novoId();
        const expiraEm = agora + ESPERA_APROVACAO_MS;
        this.banco
          .prepare(
            `INSERT INTO google_aprovacoes (id, bot_id, versao_conexao, servico, operacao, destino, resumo, estado, criada_em, expira_em)
             VALUES (?, ?, ?, ?, ?, ?, ?, 'pendente', ?, ?)`,
          )
          .run(id, botId, estadoAtual.versaoConexao, pedido.servico, pedido.operacao, pedido.destino, pedido.resumoAcao, agora, expiraEm);
        const criada = this.banco.prepare('SELECT * FROM google_aprovacoes WHERE id = ?').get(id) as unknown as LinhaAprovacaoGoogle;
        return {
          ok: true,
          resultado: {
            estado: 'aguardando_aprovacao',
            resumo: 'Ação externa aguardando aprovação da pessoa.',
            aprovacao: aprovacaoParaContrato(criada),
          },
        };
      }

      // Reserva e consome a aprovação atomicamente antes da chamada externa: sem reuso nem corrida.
      const consumida = emTransacao(this.banco, () => {
        const res = this.banco
          .prepare(
            `UPDATE google_aprovacoes
             SET estado = 'consumida'
             WHERE id = ?
               AND estado = 'aprovada'
               AND bot_id = ?
               AND versao_conexao = ?
               AND servico = ?
               AND operacao = ?
               AND destino = ?
               AND expira_em > ?`,
          )
          .run(pedido.aprovacaoId!, botId, estadoAtual.versaoConexao, pedido.servico, pedido.operacao, pedido.destino, agora);
        return Number(res.changes) === 1;
      });
      if (!consumida) return { ok: false, erro: 'aprovacao_invalida' };
    }

    const tokens = await this.obterAccessTokenValido();
    if (!tokens) return { ok: false, erro: 'token_google_invalido' };

    try {
      const saida = await this.conector.executar({
        servico: pedido.servico,
        modo: pedido.modo,
        operacao: pedido.operacao,
        destino: pedido.destino,
        parametros: pedido.parametros ?? [],
        accessToken: tokens.accessToken,
      });
      const resumo = sanitizarResumo(saida.resumo, [tokens.accessToken, tokens.refreshToken, this.clientSecret]);
      if (!resumo) return { ok: false, erro: 'resposta_insegura' };
      return { ok: true, resultado: { estado: 'executada', resumo } };
    } catch (erro) {
      if (erro instanceof ErroParametroGoogle) return { ok: false, erro: 'operacao_invalida' };
      return { ok: false, erro: 'provedor_indisponivel' };
    }
  }
}

/**
 * Na partida do servidor, toda aprovação Google que ficou `pendente` ou `aprovada` (não consumida)
 * antes de uma queda ou restauração vira `expirada`: nenhum turno anterior volta a rodar e nenhuma
 * autorização pré-queda pode ser reaproveitada.
 */
export function expirarAprovacoesGoogleNaPartida(banco: Banco, agora = Date.now()): number {
  const res = banco
    .prepare(
      `UPDATE google_aprovacoes
       SET estado = 'expirada', resolvida_em = COALESCE(resolvida_em, ?)
       WHERE estado IN ('pendente', 'aprovada')`,
    )
    .run(agora);
  return Number(res.changes);
}
