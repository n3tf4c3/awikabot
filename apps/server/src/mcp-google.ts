import type { Readable, Writable } from 'node:stream';
import { EsquemaOperacaoGoogle, LIMITES, OPERACOES_GOOGLE, SERVICOS_GOOGLE } from '@awikabot/core';
import { chamarGoogleNoServidor, TAMANHO_MAXIMO_PEDIDO_GOOGLE } from './gancho';
import { NOME_FERRAMENTA_GOOGLE_MCP, SERVIDOR_MCP_GOOGLE } from './politica';

export { NOME_FERRAMENTA_GOOGLE_MCP, SERVIDOR_MCP_GOOGLE };
export const PROTOCOLOS_MCP_ACEITOS = ['2025-03-26', '2024-11-05'] as const;

const LIMITE_CHAMADAS_CONCORRENTES = 4;

/**
 * Esquema fechado aceito pela ferramenta MCP: nunca aceita `aprovacaoId` nem campos extras.
 * Aprovação humana em escritas sempre acontece fora do turno, por aparelho pareado.
 */
const EsquemaEntradaGoogleMcp = EsquemaOperacaoGoogle.omit({ aprovacaoId: true }).strict();

const TODAS_OPERACOES_GOOGLE = Array.from(
  new Set(
    SERVICOS_GOOGLE.flatMap((servico) => [
      ...OPERACOES_GOOGLE[servico].leitura,
      ...OPERACOES_GOOGLE[servico].escrita,
    ]),
  ),
).sort();

export const DEFINICAO_FERRAMENTA_GOOGLE_MCP = {
  name: NOME_FERRAMENTA_GOOGLE_MCP,
  description:
    'Executa uma operação tipada no conector isolado do Google (Gmail, Agenda, Drive, Documentos, Apresentações ou Planilhas) usando apenas as permissões concedidas a este bot. Ações de escrita aguardam aprovação humana em um aparelho pareado.',
  inputSchema: {
    type: 'object',
    additionalProperties: false,
    required: ['servico', 'modo', 'operacao', 'destino'],
    properties: {
      servico: {
        type: 'string',
        enum: [...SERVICOS_GOOGLE],
        description: 'Serviço Google alvo.',
      },
      modo: {
        type: 'string',
        enum: ['leitura', 'escrita'],
        description: 'Modo da operação. Escritas sempre exigem resumoAcao e aprovação humana.',
      },
      operacao: {
        type: 'string',
        enum: TODAS_OPERACOES_GOOGLE,
        description: 'Operação fechada do catálogo OPERACOES_GOOGLE compatível com serviço e modo.',
      },
      destino: {
        type: 'string',
        minLength: 1,
        maxLength: LIMITES.destinoGoogle,
        description: 'Alvo da operação (ex.: endereço, ID de calendário/arquivo/documento ou pasta).',
      },
      resumoAcao: {
        type: 'string',
        minLength: 1,
        maxLength: LIMITES.resumoAprovacao,
        description: 'Obrigatório em operações de escrita: resumo claro exibido no cartão de aprovação.',
      },
      parametros: {
        type: 'array',
        maxItems: LIMITES.parametrosGoogle,
        items: {
          type: 'object',
          additionalProperties: false,
          required: ['chave', 'valor'],
          properties: {
            chave: { type: 'string', minLength: 1, maxLength: 64 },
            valor: { type: 'string', maxLength: 4000 },
          },
        },
        description: 'Parâmetros tipados opcionais da operação.',
      },
    },
  },
} as const;

type IdJsonRpc = string | number | null;

interface PedidoJsonRpc {
  jsonrpc: '2.0';
  id?: IdJsonRpc;
  method: string;
  params?: unknown;
}

function idValido(valor: unknown): valor is IdJsonRpc {
  return valor === null || typeof valor === 'string' || (typeof valor === 'number' && Number.isFinite(valor));
}

function erroJsonRpc(id: IdJsonRpc, code: number, message: string): Record<string, unknown> {
  return { jsonrpc: '2.0', id, error: { code, message } };
}

function resultadoJsonRpc(id: IdJsonRpc, result: unknown): Record<string, unknown> {
  return { jsonrpc: '2.0', id, result };
}

function operacaoCompativel(servico: (typeof SERVICOS_GOOGLE)[number], modo: 'leitura' | 'escrita', operacao: string): boolean {
  const permitidas: readonly string[] = OPERACOES_GOOGLE[servico][modo];
  return permitidas.includes(operacao);
}

export interface OpcoesMcpGoogle {
  configuracao: { porta: number; token: string } | null;
  versao: string;
  stdin?: Readable;
  stdout?: Writable;
  prazoMs?: number;
}

/**
 * Servidor MCP stdio mínimo (JSON-RPC 2.0, uma mensagem JSON por linha) sem dependências externas.
 * Expõe somente a ferramenta fechada `google_executar`, encaminhada ao canal do gancho em loopback
 * (`POST /google/executar` — local ou dentro do contêiner Podman). Não abre o banco, não lê
 * arquivos e nunca tem acesso a tokens OAuth ou credenciais do servidor.
 */
export async function executarMcpGoogle(opcoes: OpcoesMcpGoogle): Promise<void> {
  const stdin = opcoes.stdin ?? process.stdin;
  const stdout = opcoes.stdout ?? process.stdout;
  let emCurso = 0;
  const pendentes = new Set<Promise<void>>();

  const escrever = (mensagem: Record<string, unknown>): void => {
    if (!stdout.destroyed && !stdout.writableEnded) {
      stdout.write(`${JSON.stringify(mensagem)}\n`);
    }
  };

  const tratarPedido = async (pedido: PedidoJsonRpc): Promise<void> => {
    const ehNotificacao = pedido.id === undefined;
    const id: IdJsonRpc = ehNotificacao ? null : pedido.id!;

    if (ehNotificacao) {
      // Notificações JSON-RPC nunca recebem resposta.
      return;
    }

    switch (pedido.method) {
      case 'initialize': {
        const params = typeof pedido.params === 'object' && pedido.params !== null ? (pedido.params as Record<string, unknown>) : {};
        const solicitado = typeof params.protocolVersion === 'string' ? params.protocolVersion : '';
        const protocolVersion = (PROTOCOLOS_MCP_ACEITOS as readonly string[]).includes(solicitado)
          ? solicitado
          : PROTOCOLOS_MCP_ACEITOS[0];
        escrever(
          resultadoJsonRpc(id, {
            protocolVersion,
            capabilities: { tools: {} },
            serverInfo: { name: 'awikabot-google', version: opcoes.versao },
          }),
        );
        return;
      }
      case 'ping':
        escrever(resultadoJsonRpc(id, {}));
        return;
      case 'tools/list':
        escrever(resultadoJsonRpc(id, { tools: [DEFINICAO_FERRAMENTA_GOOGLE_MCP] }));
        return;
      case 'tools/call': {
        const params = typeof pedido.params === 'object' && pedido.params !== null ? (pedido.params as Record<string, unknown>) : null;
        const nome = params && typeof params.name === 'string' ? params.name : '';
        if (nome !== NOME_FERRAMENTA_GOOGLE_MCP) {
          escrever(erroJsonRpc(id, -32602, 'Ferramenta desconhecida'));
          return;
        }
        const validado = EsquemaEntradaGoogleMcp.safeParse(params?.arguments);
        if (!validado.success || !operacaoCompativel(validado.data.servico, validado.data.modo, validado.data.operacao)) {
          escrever(
            resultadoJsonRpc(id, {
              content: [{ type: 'text', text: 'Erro: dados_invalidos' }],
              isError: true,
            }),
          );
          return;
        }
        const { resposta } = await chamarGoogleNoServidor(opcoes.configuracao, JSON.stringify(validado.data), {
          prazoMs: opcoes.prazoMs,
        });
        escrever(
          resultadoJsonRpc(id, {
            content: [{ type: 'text', text: resposta.ok ? resposta.resumo : `Erro: ${resposta.erro}` }],
            isError: !resposta.ok,
          }),
        );
        return;
      }
      default:
        escrever(erroJsonRpc(id, -32601, 'Método não suportado'));
    }
  };

  const despacharLinha = (linhaBruta: string): void => {
    const linha = linhaBruta.endsWith('\r') ? linhaBruta.slice(0, -1) : linhaBruta;
    if (linha.trim() === '') return;

    let lido: unknown;
    try {
      lido = JSON.parse(linha);
    } catch {
      escrever(erroJsonRpc(null, -32700, 'JSON inválido'));
      return;
    }
    if (typeof lido !== 'object' || lido === null || Array.isArray(lido)) {
      escrever(erroJsonRpc(null, -32600, 'Pedido inválido'));
      return;
    }
    const obj = lido as Record<string, unknown>;
    if (obj.jsonrpc !== '2.0' || typeof obj.method !== 'string' || (obj.id !== undefined && !idValido(obj.id))) {
      escrever(erroJsonRpc(idValido(obj.id) ? obj.id : null, -32600, 'Pedido inválido'));
      return;
    }
    if (obj.id !== undefined && emCurso >= LIMITE_CHAMADAS_CONCORRENTES) {
      escrever(erroJsonRpc(obj.id, -32000, 'Limite de chamadas concorrentes atingido'));
      return;
    }

    const pedido: PedidoJsonRpc = {
      jsonrpc: '2.0',
      ...(obj.id !== undefined && { id: obj.id }),
      method: obj.method,
      params: obj.params,
    };

    emCurso += 1;
    const promessa = tratarPedido(pedido)
      .catch(() => {
        if (pedido.id !== undefined) escrever(erroJsonRpc(pedido.id, -32603, 'Erro interno'));
      })
      .finally(() => {
        emCurso -= 1;
        pendentes.delete(promessa);
      });
    pendentes.add(promessa);
  };

  stdin.setEncoding('utf8');
  let resto = '';
  for await (const trecho of stdin) {
    const texto = resto + String(trecho);
    const partes = texto.split('\n');
    resto = partes.pop() ?? '';
    if (Buffer.byteLength(resto, 'utf8') > TAMANHO_MAXIMO_PEDIDO_GOOGLE) {
      escrever(erroJsonRpc(null, -32600, 'Pedido grande demais'));
      break;
    }
    for (const parte of partes) {
      if (Buffer.byteLength(parte, 'utf8') > TAMANHO_MAXIMO_PEDIDO_GOOGLE) {
        escrever(erroJsonRpc(null, -32600, 'Pedido grande demais'));
        continue;
      }
      despacharLinha(parte);
    }
  }
  if (resto.trim() !== '' && Buffer.byteLength(resto, 'utf8') <= TAMANHO_MAXIMO_PEDIDO_GOOGLE) {
    despacharLinha(resto);
  }
  await Promise.all(pendentes);
}
