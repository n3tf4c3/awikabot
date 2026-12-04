import { EsquemaBotEntrada, LIMITES, MOTOR_PADRAO, type Bot, type BotEdicao, type BotEntrada } from '@awikabot/core';
import { avisosQueSeguem } from './avisos';

/**
 * O formulário do bot como a pessoa o preenche. O nome, as instruções e o modelo são texto
 * digitado; o modelo também pode vir da lista do catálogo. O motor e o esforço vêm de listas.
 * Modelo vazio é o "Auto" e esforço vazio é o "Padrão": nos dois casos, o padrão do motor. Acesso
 * vazio é o "Padrão do motor": o bot roda com o acesso escolhido para o motor dele.
 */
export interface CamposBot {
  nome: string;
  instrucoes: string;
  modelo: string;
  motor: string;
  esforco: string;
  acesso: string;
}

export type ErrosBot = Partial<Record<keyof CamposBot, string>>;

export const CAMPOS_BOT_VAZIOS: CamposBot = { nome: '', instrucoes: '', modelo: '', motor: MOTOR_PADRAO, esforco: '', acesso: '' };

/** A lista de acesso do formulário. O texto vazio segue o acesso do motor. */
export const OPCOES_DE_ACESSO: readonly { valor: string; rotulo: string }[] = [
  { valor: '', rotulo: 'Padrão do motor' },
  { valor: 'assinatura', rotulo: 'Assinatura' },
  { valor: 'chave', rotulo: 'Chave de API' },
];

const MENSAGENS: Readonly<Record<keyof CamposBot, string>> = {
  nome: `Informe um nome com até ${LIMITES.nomeBot} caracteres.`,
  instrucoes: `As instruções têm no máximo ${LIMITES.instrucoes} caracteres.`,
  modelo: `Use até ${LIMITES.modelo} caracteres, começando por letra ou número: letras, números, ponto, hífen, sublinhado, dois-pontos e colchetes.`,
  motor: 'Escolha um motor da lista.',
  esforco: 'Escolha um esforço da lista.',
  acesso: 'Escolha um acesso da lista.',
};

const CAMPOS: readonly (keyof CamposBot)[] = ['nome', 'instrucoes', 'modelo', 'motor', 'esforco', 'acesso'];

export function camposDoBot(bot: Bot): CamposBot {
  return { nome: bot.nome, instrucoes: bot.instrucoes, modelo: bot.modelo ?? '', motor: bot.motor, esforco: bot.esforco ?? '', acesso: bot.acesso ?? '' };
}

/** Valida com o esquema do contrato e devolve a entrada pronta para o servidor, ou o erro de cada campo. */
export function validarBot(campos: CamposBot): { ok: true; entrada: BotEntrada } | { ok: false; erros: ErrosBot } {
  const modelo = campos.modelo.trim();
  const lido = EsquemaBotEntrada.safeParse({
    nome: campos.nome,
    instrucoes: campos.instrucoes,
    modelo: modelo === '' ? null : modelo,
    motor: campos.motor,
    esforco: campos.esforco === '' ? null : campos.esforco,
    acesso: campos.acesso === '' ? null : campos.acesso,
  });
  if (lido.success) return { ok: true, entrada: lido.data };
  const erros: ErrosBot = {};
  for (const problema of lido.error.issues) {
    const campo = CAMPOS.find((nome) => nome === problema.path[0]);
    if (campo !== undefined) erros[campo] = MENSAGENS[campo];
  }
  return { ok: false, erros };
}

/**
 * Os avisos que a tela mostra, depois da última tentativa de salvar (`erros`), com os campos como
 * estão agora, pela regra de `avisosQueSeguem`.
 */
export function errosAposMudanca(erros: ErrosBot, campos: CamposBot): ErrosBot {
  if (Object.keys(erros).length === 0) return erros;
  const lido = validarBot(campos);
  return avisosQueSeguem(erros, lido.ok ? {} : lido.erros);
}

/** Só os campos que mudaram em relação ao bot, para o `PATCH`. `null` quando nada mudou. O motor nunca vai: é da criação. */
export function edicaoDoBot(bot: Bot, entrada: BotEntrada): BotEdicao | null {
  const edicao: BotEdicao = {};
  if (entrada.nome !== bot.nome) edicao.nome = entrada.nome;
  if (entrada.instrucoes !== bot.instrucoes) edicao.instrucoes = entrada.instrucoes;
  if (entrada.modelo !== bot.modelo) edicao.modelo = entrada.modelo;
  if (entrada.esforco !== bot.esforco) edicao.esforco = entrada.esforco;
  if (entrada.acesso !== bot.acesso) edicao.acesso = entrada.acesso;
  return Object.keys(edicao).length > 0 ? edicao : null;
}
