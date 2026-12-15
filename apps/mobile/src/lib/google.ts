import {
  SERVICOS_GOOGLE,
  type EstadoServicoGoogle,
  type IntegracaoGoogle,
  type PermissaoGoogleDoBot,
  type ServicoGoogle,
  type SolicitacaoServicoGoogle,
} from '@awikabot/core';
import { ErroApi, mensagemDeErro } from './erros';

export const SERVIDOR_SEM_GOOGLE =
  'Este servidor ainda não suporta integrações Google. Atualize o servidor para conectar Gmail, Agenda, Drive, Docs, Slides e Sheets.';

export const REDIRECT_PADRAO_OAUTH_GOOGLE = 'http://127.0.0.1:43210/google/callback';

export interface EscopoPrevistoGoogle {
  readonly servico: ServicoGoogle;
  readonly rotulo: string;
  readonly escopo: string;
}

const NOMES: Readonly<Record<ServicoGoogle, string>> = {
  gmail: 'Gmail',
  calendar: 'Google Agenda',
  drive: 'Google Drive',
  docs: 'Google Docs',
  slides: 'Google Slides',
  sheets: 'Google Sheets',
};

const NOMES_CURTOS: Readonly<Record<ServicoGoogle, string>> = {
  gmail: 'Gmail',
  calendar: 'Agenda',
  drive: 'Drive',
  docs: 'Docs',
  slides: 'Slides',
  sheets: 'Sheets',
};

export function nomeDoServicoGoogle(servico: ServicoGoogle): string {
  return NOMES[servico];
}

export function nomeCurtoDoServicoGoogle(servico: ServicoGoogle): string {
  return NOMES_CURTOS[servico];
}

export function rotuloDoServicoNaConta(estado: EstadoServicoGoogle): string {
  if (estado.leituraConcedida && estado.escritaConcedida) return 'Leitura e escrita';
  if (estado.leituraConcedida) return 'Leitura';
  if (estado.escritaConcedida) return 'Escrita';
  return 'Não conectado';
}

/** Resumo curto dos serviços Google habilitados num bot, ou `null` quando todos estão desligados. */
export function resumoDosServicosDoBot(servicos?: readonly ServicoGoogle[] | null): string | null {
  if (!servicos || servicos.length === 0) return null;
  const ordenados = SERVICOS_GOOGLE.filter((s) => servicos.includes(s));
  if (ordenados.length === 0) return null;
  return `Google: ${ordenados.map(nomeCurtoDoServicoGoogle).join(', ')}`;
}

/** Seleção inicial de escopos OAuth a partir do que a conta já tem concedido. */
export function selecaoInicialOAuth(integracao: IntegracaoGoogle): SolicitacaoServicoGoogle[] {
  return SERVICOS_GOOGLE.map((servico) => {
    const atual = integracao.servicos.find((s) => s.servico === servico);
    return {
      servico,
      leitura: atual?.leituraConcedida ?? false,
      escrita: atual?.escritaConcedida ?? false,
    };
  });
}

export function alternarSelecaoServico(
  lista: readonly SolicitacaoServicoGoogle[],
  servico: ServicoGoogle,
  modo: 'leitura' | 'escrita',
): SolicitacaoServicoGoogle[] {
  return lista.map((item) =>
    item.servico !== servico ? item : { ...item, [modo]: !item[modo] },
  );
}

/** Prévia exata dos escopos OAuth que serão pedidos ao Google antes de abrir o consentimento. */
export function escoposPrevistos(
  integracao: IntegracaoGoogle,
  selecao: readonly SolicitacaoServicoGoogle[],
): EscopoPrevistoGoogle[] {
  const saida: EscopoPrevistoGoogle[] = [];
  for (const item of selecao) {
    const info = integracao.servicos.find((s) => s.servico === item.servico);
    if (!info) continue;
    if (item.leitura) {
      saida.push({ servico: item.servico, rotulo: info.descricaoLeitura, escopo: info.escopoLeitura });
    }
    if (item.escrita) {
      saida.push({ servico: item.servico, rotulo: info.descricaoEscrita, escopo: info.escopoEscrita });
    }
  }
  return saida;
}

export function permissoesVaziasDoBot(): PermissaoGoogleDoBot[] {
  return SERVICOS_GOOGLE.map((servico) => ({ servico, leitura: false, escrita: false }));
}

export function normalizarPermissoesDoBot(permissoes: readonly PermissaoGoogleDoBot[]): PermissaoGoogleDoBot[] {
  return SERVICOS_GOOGLE.map((servico) => {
    const atual = permissoes.find((p) => p.servico === servico);
    return { servico, leitura: atual?.leitura ?? false, escrita: atual?.escrita ?? false };
  });
}

export function servicosAtivosDasPermissoes(permissoes: readonly PermissaoGoogleDoBot[]): ServicoGoogle[] {
  return SERVICOS_GOOGLE.filter((servico) => {
    const item = permissoes.find((p) => p.servico === servico);
    return Boolean(item && (item.leitura || item.escrita));
  });
}

export function ehServidorSemGoogle(erro: unknown): boolean {
  return erro instanceof ErroApi && erro.status === 404 && erro.codigo === 'nao_encontrado';
}

const ERROS_GOOGLE: Readonly<Record<string, string>> = {
  oauth_nao_configurado: 'Configure AWIKA_GOOGLE_CLIENT_ID no servidor para habilitar o OAuth do Google.',
  redirect_invalido: 'O endereço de retorno OAuth precisa usar https:// ou loopback.',
  estado_oauth_invalido: 'O fluxo de autorização expirou ou já foi usado. Inicie outro.',
  troca_oauth_falhou: 'O Google recusou o código informado. Gere uma nova autorização.',
  conta_desconectada: 'Conecte uma conta Google antes de executar ações.',
  escopo_google_insuficiente: 'A conta Google não concedeu este escopo. Atualize o consentimento.',
  permissao_negada: 'Este bot não tem permissão para essa ação no serviço escolhido.',
  aprovacao_invalida: 'A aprovação expirou, já foi usada ou não corresponde a esta ação.',
};

export function descreverErroGoogle(erro: unknown): string {
  if (erro instanceof ErroApi) {
    const especifica = ERROS_GOOGLE[erro.codigo];
    if (especifica !== undefined) return especifica;
  }
  return mensagemDeErro(erro);
}
