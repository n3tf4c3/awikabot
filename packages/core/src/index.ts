import { z } from 'zod';
export { lerSkill, confereSaida, type FormatoDaSkill, type UsoDaSkill } from './skill';

/** Versão do contrato entre servidor e app. Sobe quando uma mudança quebra clientes antigos. */
export const VERSAO_PROTOCOLO = 1;

/** Intervalo do sinal de vida (`event: ping`) do fluxo de eventos, em milissegundos. */
export const INTERVALO_PING_MS = 15_000;

/** Limites compartilhados: o servidor valida com eles e o app os usa nos campos. */
export const LIMITES = {
  nomeDispositivo: 60,
  nomeBot: 60,
  nomeProfissao: 40,
  skill: 4000,
  memoriaBot: 6000,
  trechoMemoria: 600,
  nomeTemplate: 60,
  nomeAmbiente: 60,
  /** Templates que um servidor guarda, com os três de fábrica na conta. */
  templates: 100,
  /** Ambientes que um servidor guarda. O ambiente com tarefa, arquivada inclusive, não se apaga. */
  ambientes: 200,
  membrosDoCanal: 12,
  etapasDoCanal: 4,
  pedidoDoCanal: 4000,
  previaDoCanal: 2000,
  pedidosPorCanalNaTela: 20,
  nomeFluxoDoCanal: 60,
  fluxosDoCanal: 30,
  tituloTarefa: 120,
  /** Deixa folga para o título, a frase da nova tentativa e o comentário da revisão caberem em `texto`. */
  descricaoTarefa: 16_000,
  prioridadeMaxima: 3,
  /** Tarefas não arquivadas que um ambiente guarda. */
  tarefasAtivasPorAmbiente: 200,
  /** Tarefas arquivadas que uma página de `GET /v1/ambientes/:id/tarefas/arquivadas` devolve. */
  arquivadasPorPagina: 50,
  instrucoes: 8000,
  modelo: 80,
  texto: 20_000,
  mensagensPorPagina: 50,
  ferramenta: 100,
  resumoAprovacao: 4000,
  chaveDeApi: 512,
  /** A nota de uma passagem de tarefa: o motivo que a revisão deu, ou por que ela subiu à pessoa. */
  notaDaPassagem: 2000,
  /** Pendências que `GET /v1/pendencias` devolve numa resposta; passando disso, a lista diz que há mais. */
  pendenciasNaLista: 500,
  /** Rotinas que um servidor guarda: é um dos freios do gasto sem ninguém olhando. */
  rotinas: 50,
  /** Execuções que o histórico de uma rotina guarda; as mais antigas saem. */
  execucoesPorRotina: 100,
  /** O nome de um fuso da IANA, como `America/Sao_Paulo`. */
  fuso: 64,
  /** Destino ou identificador de recurso numa operação Google (e-mail, calendário, arquivo). */
  destinoGoogle: 240,
  /** Número máximo de parâmetros tipados numa operação Google. */
  parametrosGoogle: 20,
} as const;

/** Quanto tempo um pedido de aprovação espera pela pessoa antes de ser negado sozinho. */
export const ESPERA_APROVACAO_MS = 15 * 60_000;

const Id = z.string().regex(/^[a-z0-9]{16}$/);
/** Milissegundos desde 1970. */
const Instante = z.number().int().nonnegative();
/**
 * Um valor de vocabulário que o servidor devolve: o desfecho e a causa de uma tarefa, a revisão de um
 * template. Texto, não enum: um valor novo no servidor não invalida a resposta num cliente antigo.
 */
const Rotulo = z.string().regex(/^[a-z][a-z_]{0,39}$/);

/** Resposta de `GET /healthz`, que não pede token: só o estado, sem nada que identifique o servidor. */
export const EsquemaSaude = z.strictObject({ status: z.literal('ok') });
export type Saude = z.infer<typeof EsquemaSaude>;

/** O que o app precisa saber do servidor. Só sai na resposta do pareamento. */
export const EsquemaInfoDoServidor = z.object({
  versao: z.string().min(1).max(64),
  protocolo: z.number().int().positive(),
});
export type InfoDoServidor = z.infer<typeof EsquemaInfoDoServidor>;

/** Corpo de toda resposta de erro. `erro` é um código estável, não um texto para a tela. */
export const EsquemaErro = z.object({ erro: z.string().min(1).max(64) });
export type Erro = z.infer<typeof EsquemaErro>;

// --- Pareamento -------------------------------------------------------------

/** Tira espaços e hifens e põe em maiúsculas, para aceitar o código como a pessoa digitar. */
export function normalizarCodigoPareamento(codigo: string): string {
  return codigo.replace(/[\s-]/g, '').toUpperCase();
}

export const EsquemaPedidoPareamento = z.object({
  codigo: z.string().max(40).transform(normalizarCodigoPareamento).pipe(z.string().regex(/^[A-Z2-7]{12}$/)),
  nome: z.string().trim().min(1).max(LIMITES.nomeDispositivo),
});
export type PedidoPareamento = z.infer<typeof EsquemaPedidoPareamento>;

export const EsquemaDispositivo = z.object({
  id: Id,
  nome: z.string().min(1).max(LIMITES.nomeDispositivo),
  criadoEm: Instante,
});
export type Dispositivo = z.infer<typeof EsquemaDispositivo>;

/**
 * Corpo de `PUT /v1/dispositivo/aviso`: o endereço de aviso push deste aparelho, que o serviço de
 * push da Expo entrega. Com ele, o servidor avisa o aparelho de um pedido de aprovação mesmo com o
 * app fechado. O aviso leva só o nome do bot, nunca o pedido.
 */
export const EsquemaAvisoDoDispositivo = z.object({
  endereco: z.string().regex(/^(ExponentPushToken|ExpoPushToken)\[[A-Za-z0-9_-]{8,200}\]$/),
});
export type AvisoDoDispositivo = z.infer<typeof EsquemaAvisoDoDispositivo>;

/** O token só aparece aqui, uma vez. O servidor guarda apenas o hash dele. */
export const EsquemaRespostaPareamento = z.object({
  token: z.string().min(43).max(64),
  dispositivo: EsquemaDispositivo,
  servidor: EsquemaInfoDoServidor,
});
export type RespostaPareamento = z.infer<typeof EsquemaRespostaPareamento>;

// --- Catálogo de motores ----------------------------------------------------

/** O motor de todo bot que não diz o seu, inclusive os criados antes de o campo existir. */
export const MOTOR_PADRAO = 'claude-code';

/** Identificador de motor. Texto, não enum: um motor novo no servidor não invalida o bot num cliente antigo. */
const IdMotor = z.string().regex(/^[a-z][a-z0-9-]{0,39}$/);
/** Nome de modelo do motor. O formato restrito impede que vire uma opção de linha de comando. */
const Modelo = z.string().trim().min(1).max(LIMITES.modelo).regex(/^[A-Za-z0-9][A-Za-z0-9._:[\]-]*$/);
/** Nível de esforço do motor. Só vale um que o catálogo lista para o motor do bot; o servidor confere. */
const Esforco = z.string().regex(/^[a-z][a-z0-9-]{0,19}$/);
const NomeNoCatalogo = z.string().min(1).max(60);

/** Um modelo que o catálogo sugere. A lista sugere e não bloqueia: outro modelo vale se passar no formato. */
export const EsquemaModeloSugerido = z.object({ id: Modelo, nome: NomeNoCatalogo });
export type ModeloSugerido = z.infer<typeof EsquemaModeloSugerido>;

export const EsquemaEsforcoDoMotor = z.object({ id: Esforco, nome: NomeNoCatalogo });
export type EsforcoDoMotor = z.infer<typeof EsquemaEsforcoDoMotor>;

export const EsquemaMotorDoCatalogo = z.object({
  id: IdMotor,
  nome: NomeNoCatalogo,
  /** Agente conversa, usa ferramentas e pede aprovação; decisor só responde a uma pergunta fechada. */
  familia: z.enum(['agente', 'decisor']),
  /** Em ordem de exibição. A lista do app põe "Auto", o modelo padrão do motor, antes deles. */
  modelos: z.array(EsquemaModeloSugerido),
  /** Vazio quando o motor não aceita escolher o esforço. */
  esforcos: z.array(EsquemaEsforcoDoMotor),
  papeis: z.array(z.enum(['orquestrador', 'worker', 'decisao'])),
  /** O motor passou pela validação de produção. */
  pronto: z.boolean(),
  /** Este servidor permite criar bots de teste mesmo antes da validação. */
  emProva: z.boolean().optional(),
});
export type MotorDoCatalogo = z.infer<typeof EsquemaMotorDoCatalogo>;

/** Resposta de `GET /v1/catalogo`. */
export const EsquemaCatalogo = z.object({ motores: z.array(EsquemaMotorDoCatalogo) });
export type Catalogo = z.infer<typeof EsquemaCatalogo>;

// --- Acesso dos motores -----------------------------------------------------

/**
 * Como o servidor roda um motor: pela assinatura, com o login feito no servidor pela ferramenta do
 * próprio motor, ou por uma chave de API que a pessoa guardou pelo app. Vale para o juiz e para os
 * bots do motor que não escolheram o próprio acesso.
 */
export const EsquemaModoDeAcesso = z.enum(['assinatura', 'chave']);
export type ModoDeAcesso = z.infer<typeof EsquemaModoDeAcesso>;

export const EsquemaAcessoDoMotor = z.object({
  motor: IdMotor,
  nome: NomeNoCatalogo,
  /** Um motor ainda em prova não aparece para criar bot, mas já pode ter o acesso configurado. */
  pronto: z.boolean(),
  modo: EsquemaModoDeAcesso,
  /** Há uma chave de API guardada no servidor para este motor. A chave em si nunca sai dele. */
  chaveGuardada: z.boolean(),
  /** O login da assinatura no servidor. `desconhecida`: o servidor não sabe conferir o deste motor. */
  assinatura: z.enum(['conectada', 'ausente', 'desconhecida']),
  /** Evidência mais recente deste perfil no servidor. Ausente quando só se sabe se o arquivo existe. */
  estadoLogin: z.enum(['verificando', 'usado', 'recusado', 'indisponivel', 'expirando', 'vencido']).optional(),
});
export type AcessoDoMotor = z.infer<typeof EsquemaAcessoDoMotor>;

/** Resposta de `GET /v1/motores/acessos`: os motores de agente do catálogo, na ordem dele. */
export const EsquemaListaAcessos = z.object({ acessos: z.array(EsquemaAcessoDoMotor) });
export type ListaAcessos = z.infer<typeof EsquemaListaAcessos>;

/** Corpo de `PUT /v1/motores/:id/acesso`. A chave só vale como modo depois de guardada. */
export const EsquemaEscolhaDeAcesso = z.object({ modo: EsquemaModoDeAcesso });
export type EscolhaDeAcesso = z.infer<typeof EsquemaEscolhaDeAcesso>;

/**
 * Corpo de `PUT /v1/motores/:id/chave`: a chave de API do motor, que o servidor guarda fora do banco
 * e do backup e só entrega ao processo do motor. Nenhuma resposta a devolve. Caracteres visíveis do
 * ASCII, sem espaço: é o formato das chaves dos três motores, e nada nela vira opção de comando.
 */
export const EsquemaChaveDoMotor = z.object({
  chave: z
    .string()
    .trim()
    .min(8)
    .max(LIMITES.chaveDeApi)
    .regex(/^[\x21-\x7E]+$/),
});
export type ChaveDoMotor = z.infer<typeof EsquemaChaveDoMotor>;

// --- Bots -------------------------------------------------------------------

/** Serviços do Google suportados no plano de controle, em ordem fixa de exibição. */
export const SERVICOS_GOOGLE = ['gmail', 'calendar', 'drive', 'docs', 'slides', 'sheets'] as const;
export type ServicoGoogle = (typeof SERVICOS_GOOGLE)[number];
export const EsquemaServicoGoogle = z.enum(SERVICOS_GOOGLE);

const NomeBot = z.string().trim().min(1).max(LIMITES.nomeBot);
const Instrucoes = z.string().max(LIMITES.instrucoes);

/**
 * As cores que a pessoa pode escolher para o bot, na ordem em que os apps as mostram. Cada app
 * tem o tom de cada uma nos seus temas. Acrescentar uma cor é acrescentar no fim, e o app que
 * não a conhece mostra a cor automática.
 */
export const CORES_DE_BOT = ['menta', 'coral', 'ambar', 'lavanda', 'ceu', 'rosa'] as const;
export type CorDeBot = (typeof CORES_DE_BOT)[number];
/** O que o servidor aceita gravar: uma cor da lista, ou `null`, a automática. */
export const EsquemaCorDeBot = z.enum(CORES_DE_BOT);
/** O que o servidor devolve. Texto, não enum: uma cor nova não invalida o bot num cliente antigo. */
const CorGravada = z.string().regex(/^[a-z][a-z0-9-]{0,19}$/);

/** A profissão escolhe o limite de ferramentas no servidor. O nome e o Markdown nunca concedem permissões. */
export const FUNCOES = ['agenda', 'redacao', 'revisao', 'pesquisa', 'programacao', 'analise', 'personalizada'] as const;
export type Funcao = (typeof FUNCOES)[number];
const FuncaoValida = z.string().refine((id): id is Funcao => FUNCOES.some((f) => f === id));
const Proxima = z.string().refine((id) => id === '' || FUNCOES.some((f) => f === id));
const TituloProfissional = z.string().trim().min(1).max(LIMITES.nomeProfissao).regex(/^[^\r\n\0]+$/);
const Skill = z.string().trim().min(1).max(LIMITES.skill).refine((s) => !s.includes('\0'));
const VersaoPerfil = z.number().int().nonnegative();
export const EsquemaProfissao = z.object({
  funcao: FuncaoValida, titulo: TituloProfissional, skill: Skill, ferramentas: z.string().min(1), emblema: z.string().min(1),
});
export type Profissao = z.infer<typeof EsquemaProfissao>;
export const EsquemaBiblioteca = z.object({ profissoes: z.array(EsquemaProfissao) });
export const EsquemaEspecialidade = z.object({
  funcao: z.string(), titulo: TituloProfissional, emblema: z.string(), versao: VersaoPerfil, proxima: z.string(),
});
export type Especialidade = z.infer<typeof EsquemaEspecialidade>;
export const EsquemaPerfilProfissional = z.strictObject({
  funcao: FuncaoValida, titulo: TituloProfissional, skill: Skill, proxima: Proxima, versao: VersaoPerfil,
  memoria: z.string().max(LIMITES.memoriaBot).refine((s) => !s.includes('\0')),
}).refine((p) => p.proxima !== p.funcao, 'não pode delegar para a própria função');
export type PerfilProfissional = z.infer<typeof EsquemaPerfilProfissional>;

export const EsquemaBotEntrada = z.object({
  perfil: EsquemaPerfilProfissional.optional(),
  nome: NomeBot,
  instrucoes: Instrucoes.default(''),
  modelo: Modelo.nullable().default(null),
  /** Escolhido na criação; a edição não o muda. */
  motor: IdMotor.default(MOTOR_PADRAO),
  /** `null` é o esforço padrão do motor. */
  esforco: Esforco.nullable().default(null),
  /** Sem o campo, a cor automática, que o app tira do id do bot. */
  cor: EsquemaCorDeBot.optional(),
  /**
   * Como este bot roda o motor dele: pela assinatura ou pela chave de API guardada para o motor.
   * `null` segue o acesso escolhido para o motor inteiro. A chave só vale com uma guardada.
   */
  acesso: EsquemaModoDeAcesso.nullable().default(null),
});
export type BotEntrada = z.infer<typeof EsquemaBotEntrada>;

/** Sem `motor`: a sessão que guarda a conversa é do motor, e trocá-lo a perderia. Um `motor` aqui é ignorado. */
export const EsquemaBotEdicao = z
  .object({
    nome: NomeBot.optional(),
    perfil: EsquemaPerfilProfissional.optional(),
    instrucoes: Instrucoes.optional(),
    modelo: Modelo.nullable().optional(),
    esforco: Esforco.nullable().optional(),
    cor: EsquemaCorDeBot.nullable().optional(),
    /**
     * `null` volta a seguir o acesso do motor. Num motor que guarda a conversa junto do acesso, a
     * troca começa uma conversa nova com o modelo.
     */
    acesso: EsquemaModoDeAcesso.nullable().optional(),
  })
  .refine((edicao) => Object.values(edicao).some((valor) => valor !== undefined), { message: 'edição vazia' });
export type BotEdicao = z.infer<typeof EsquemaBotEdicao>;

export const EsquemaBot = z.object({
  especialidade: EsquemaEspecialidade.optional(),
  id: Id,
  nome: NomeBot,
  instrucoes: Instrucoes,
  /** `null` é o "Auto": o modelo padrão do motor. */
  modelo: Modelo.nullable(),
  /** Um servidor anterior a este campo não o manda; o bot dele é do motor padrão. */
  motor: IdMotor.default(MOTOR_PADRAO),
  /** `null` é o esforço padrão do motor. Um servidor anterior a este campo não o manda. */
  esforco: Esforco.nullable().default(null),
  /** `null` é a cor automática. Um servidor anterior a este campo não o manda. */
  cor: CorGravada.nullable().default(null),
  /** `null` segue o acesso do motor. Um servidor anterior a este campo não o manda. */
  acesso: EsquemaModoDeAcesso.nullable().default(null),
  criadoEm: Instante,
  atualizadoEm: Instante,
  /** O bot está ocupado: responde na conversa ou roda uma tarefa. */
  turnoAtivo: z.boolean(),
  /**
   * A tarefa que o bot está rodando; `null` se o turno ativo, havendo um, é da conversa. Um servidor
   * anterior a este campo não o manda.
   */
  tarefaAtiva: Id.nullable().default(null),
  /** Serviços Google com ao menos leitura ou escrita habilitada para este bot. Ausente quando nenhum. */
  servicosGoogle: z.array(EsquemaServicoGoogle).optional(),
});
export type Bot = z.infer<typeof EsquemaBot>;

export const EsquemaListaBots = z.object({ bots: z.array(EsquemaBot) });
export type ListaBots = z.infer<typeof EsquemaListaBots>;

// --- Templates --------------------------------------------------------------

const NomeTemplate = z.string().trim().min(1).max(LIMITES.nomeTemplate);

/**
 * Quem confere a entrega de uma tarefa do template antes de ela ir a Concluída. `nenhuma`: o turno
 * completo conclui a tarefa. `juiz`: a tarefa espera em Revisão, e o juiz do servidor diz se a
 * entrega atende ao que ela pede. `bot`: o bot escolhido no template revisa a entrega, seguindo o
 * template do revisor se houver um.
 */
export const REVISOES_DE_TEMPLATE = ['nenhuma', 'juiz', 'bot'] as const;
export type RevisaoDeTemplate = (typeof REVISOES_DE_TEMPLATE)[number];
/** O que o servidor aceita gravar. */
export const EsquemaRevisaoDeTemplate = z.enum(REVISOES_DE_TEMPLATE);

/**
 * A revisão tem de fechar: `bot` pede o bot revisor e aceita um template para ele; nas outras
 * revisões os dois campos ficam vazios. Vale para a entrada e para o template depois de uma edição,
 * que o servidor confere de novo.
 */
export function revisaoCompleta(revisao: {
  revisao: string;
  revisorBotId: string | null;
  revisorTemplateId: string | null;
}): boolean {
  if (revisao.revisao === 'bot') return revisao.revisorBotId !== null;
  return revisao.revisorBotId === null && revisao.revisorTemplateId === null;
}

/**
 * O papel de um bot numa tarefa: as instruções desse tipo de trabalho, como "Programador" ou
 * "Revisor". É escolhido na tarefa, não no bot: o mesmo bot programa numa e revisa em outra.
 */
export const EsquemaTemplateEntrada = z
  .object({
    nome: NomeTemplate,
    instrucoes: Instrucoes.default(''),
    revisao: EsquemaRevisaoDeTemplate.default('nenhuma'),
    /** O bot que revisa a entrega; vale só, e sempre, quando `revisao` é `bot`. */
    revisorBotId: Id.nullable().default(null),
    /** Papel opcional do bot revisor; só vale quando `revisao` é `bot`. */
    revisorTemplateId: Id.nullable().default(null),
  })
  .refine((template) => (template.revisao === 'bot') === (template.revisorBotId !== null), {
    message: 'o bot revisor vale só, e sempre, em bot',
    path: ['revisorBotId'],
  })
  .refine((template) => template.revisao === 'bot' || template.revisorTemplateId === null, {
    message: 'o template do revisor só vale em bot',
    path: ['revisorTemplateId'],
  });
export type TemplateEntrada = z.infer<typeof EsquemaTemplateEntrada>;

export const EsquemaTemplateEdicao = z
  .object({
    nome: NomeTemplate.optional(),
    instrucoes: Instrucoes.optional(),
    revisao: EsquemaRevisaoDeTemplate.optional(),
    revisorBotId: Id.nullable().optional(),
    revisorTemplateId: Id.nullable().optional(),
  })
  .refine((edicao) => Object.values(edicao).some((valor) => valor !== undefined), { message: 'edição vazia' });
export type TemplateEdicao = z.infer<typeof EsquemaTemplateEdicao>;

export const EsquemaTemplate = z.object({
  id: Id,
  nome: NomeTemplate,
  instrucoes: Instrucoes,
  /**
   * Texto, não enum, como a cor do bot: uma revisão nova no servidor não invalida o template num
   * cliente antigo. Um servidor anterior a este campo não o manda, e o template dele não pede revisão.
   */
  revisao: Rotulo.default('nenhuma'),
  /** O bot que revisa as entregas deste template; `null` quando não revisa por bot. */
  revisorBotId: Id.nullable().default(null),
  /** O template que o bot revisor segue; `null` quando roda só com as próprias instruções. */
  revisorTemplateId: Id.nullable().default(null),
  criadoEm: Instante,
  atualizadoEm: Instante,
});
export type Template = z.infer<typeof EsquemaTemplate>;

/** Resposta de `GET /v1/templates`, do mais antigo para o mais novo. */
export const EsquemaListaTemplates = z.object({ templates: z.array(EsquemaTemplate) });
export type ListaTemplates = z.infer<typeof EsquemaListaTemplates>;

// --- Conversa ---------------------------------------------------------------

export const EsquemaMensagem = z.object({
  id: Id,
  botId: Id,
  /** Ordem dentro do bot, a partir de 1. Serve de cursor da paginação. */
  seq: z.number().int().positive(),
  papel: z.enum(['usuario', 'bot']),
  texto: z.string(),
  estado: z.enum(['completa', 'em_andamento', 'parada', 'falhou']),
  criadaEm: Instante,
  /** `null` na conversa do bot. Um servidor anterior a este campo não o manda. */
  tarefaId: Id.nullable().default(null),
});
export type Mensagem = z.infer<typeof EsquemaMensagem>;

export const EsquemaPedidoTurno = z.object({
  texto: z.string().trim().min(1).max(LIMITES.texto),
});
export type PedidoTurno = z.infer<typeof EsquemaPedidoTurno>;

export const EsquemaRespostaTurno = z.object({
  usuario: EsquemaMensagem,
  bot: EsquemaMensagem,
});
export type RespostaTurno = z.infer<typeof EsquemaRespostaTurno>;

// --- Aprovações -------------------------------------------------------------

/**
 * Pedido do bot para usar uma ferramenta que muda algo: rodar um comando, gravar um
 * arquivo, acessar a rede. A ação só acontece depois de `aprovada`. Sem resposta em
 * `ESPERA_APROVACAO_MS`, ou se o turno acabar antes, o pedido fica `expirada` e a ação não roda.
 */
export const EsquemaAprovacao = z.object({
  id: Id,
  botId: Id,
  /** A resposta do bot que estava em andamento quando o pedido surgiu. */
  mensagemId: Id,
  /** Nome da ferramenta do motor, como "Bash" ou "Write". */
  ferramenta: z.string().min(1).max(LIMITES.ferramenta),
  /** O que a pessoa lê no cartão: o comando, o arquivo ou o endereço. */
  resumo: z.string().max(LIMITES.resumoAprovacao),
  estado: z.enum(['pendente', 'aprovada', 'negada', 'expirada']),
  criadaEm: Instante,
  resolvidaEm: Instante.nullable(),
  /** A tarefa em cujo turno o pedido surgiu; `null` na conversa do bot. */
  tarefaId: Id.nullable().default(null),
});
export type Aprovacao = z.infer<typeof EsquemaAprovacao>;

/** Resposta de `GET /v1/aprovacoes`: só as pendentes, de todos os bots, da mais antiga para a mais nova. */
export const EsquemaListaAprovacoes = z.object({ aprovacoes: z.array(EsquemaAprovacao) });
export type ListaAprovacoes = z.infer<typeof EsquemaListaAprovacoes>;

/** Resposta de `GET /v1/bots/:id/mensagens`: uma página da conversa, em ordem crescente de `seq`. */
export const EsquemaListaMensagens = z.object({
  mensagens: z.array(EsquemaMensagem),
  temMais: z.boolean(),
  /**
   * Os pedidos de aprovação já resolvidos que surgiram nas mensagens desta página, do mais antigo
   * para o mais novo. Os pendentes não vêm aqui: saem em `GET /v1/aprovacoes` e pelo fluxo de
   * eventos. Um servidor anterior a este campo não o manda, e a página vale sem ele.
   */
  aprovacoes: z.array(EsquemaAprovacao).optional(),
});
export type ListaMensagens = z.infer<typeof EsquemaListaMensagens>;

/** Corpo de `POST /v1/aprovacoes/:id`. */
export const EsquemaDecisaoAprovacao = z.object({ decisao: z.enum(['aprovar', 'negar']) });
export type DecisaoAprovacao = z.infer<typeof EsquemaDecisaoAprovacao>;

// --- Ambientes --------------------------------------------------------------

const NomeAmbiente = z.string().trim().min(1).max(LIMITES.nomeAmbiente);

/**
 * Um ambiente é uma pasta de trabalho no servidor e as tarefas que rodam nela, uma por vez. A pasta
 * sai do id, que o servidor gera: o nome é só o que a pessoa lê.
 */
export const EsquemaAmbienteEntrada = z.object({ nome: NomeAmbiente });
export type AmbienteEntrada = z.infer<typeof EsquemaAmbienteEntrada>;

export const EsquemaAmbienteEdicao = z.object({ nome: NomeAmbiente });
export type AmbienteEdicao = z.infer<typeof EsquemaAmbienteEdicao>;

export const EsquemaAmbiente = z.object({
  id: Id,
  nome: NomeAmbiente,
  criadoEm: Instante,
  atualizadoEm: Instante,
});
export type Ambiente = z.infer<typeof EsquemaAmbiente>;

/** Resposta de `GET /v1/ambientes`, do mais antigo para o mais novo. */
export const EsquemaListaAmbientes = z.object({ ambientes: z.array(EsquemaAmbiente) });
export type ListaAmbientes = z.infer<typeof EsquemaListaAmbientes>;

// Um ambiente pode ser usado como canal. A ordem é uma sequência finita, escolhida pela pessoa.
const membrosDistintos = (maximo: number) =>
  z.array(Id).min(1).max(maximo).refine((ids) => new Set(ids).size === ids.length, 'membro repetido');
const OrdemDoCanal = membrosDistintos(LIMITES.etapasDoCanal);
const TextoDoCanal = z.string().trim().min(1).max(LIMITES.pedidoDoCanal);
const NomeFluxoDoCanal = z.string().trim().min(1).max(LIMITES.nomeFluxoDoCanal);
export const EsquemaConfiguracaoDoCanal = z.strictObject({
  membros: membrosDistintos(LIMITES.membrosDoCanal),
  liderId: Id.nullable(),
}).refine(({ membros, liderId }) => liderId === null || membros.includes(liderId), 'líder fora da equipe');
export type ConfiguracaoDoCanal = z.infer<typeof EsquemaConfiguracaoDoCanal>;
export const EsquemaDelegacao = z.strictObject({ inicio: Id.optional(), funcao: FuncaoValida.optional() })
  .refine(({ inicio, funcao }) => (inicio === undefined) !== (funcao === undefined), 'escolha o bot ou a função inicial');
export const EsquemaTrechoMemoria = z.strictObject({
  origem: Id, destino: Id, versao: VersaoPerfil, linha: z.number().int().nonnegative(),
});
export type TrechoMemoria = z.infer<typeof EsquemaTrechoMemoria>;
export const EsquemaEnvioAoCanal = z.strictObject({
  funcaoInicial: FuncaoValida.optional(),
  compartilhar: EsquemaTrechoMemoria.optional(),
  chave: z.string().regex(/^[a-zA-Z0-9_-]{8,64}$/),
  texto: TextoDoCanal,
  ordem: OrdemDoCanal,
});
export type EnvioAoCanal = z.infer<typeof EsquemaEnvioAoCanal>;
export const EsquemaConsultaAoLider = z.strictObject({ texto: TextoDoCanal });
export const EsquemaSugestaoDoCanal = z.object({ ordem: OrdemDoCanal });
export type SugestaoDoCanal = z.infer<typeof EsquemaSugestaoDoCanal>;
// O último cartão visto identifica a versão do fio. Um repasse atrasado não anexa uma segunda etapa.
const DestinoDoCanal = { pedidoId: Id, tarefaId: Id };
export const EsquemaRepasseDoCanal = z.strictObject({ ...DestinoDoCanal, botId: Id });
export const EsquemaNovoFluxoDoCanal = z.strictObject({ ...DestinoDoCanal, nome: NomeFluxoDoCanal });
export const EsquemaParadaDoCanal = z.strictObject({ ...DestinoDoCanal, tentativa: z.number().int().nonnegative() });
export type RepasseDoCanal = z.infer<typeof EsquemaRepasseDoCanal>;
export type NovoFluxoDoCanal = z.infer<typeof EsquemaNovoFluxoDoCanal>;
export type ParadaDoCanal = z.infer<typeof EsquemaParadaDoCanal>;
export const EsquemaEtapaDoCanal = z.object({
  tarefaId: Id,
  botId: Id,
  coluna: Rotulo,
  tentativa: z.number().int().nonnegative(),
  resposta: z.string().max(LIMITES.previaDoCanal).nullable(),
  desfecho: Rotulo.nullable(),
});
export type EtapaDoCanal = z.infer<typeof EsquemaEtapaDoCanal>;
export const EsquemaPedidoDoCanal = z.object({
  revisaoPrivada: z.boolean().optional(),
  id: Id,
  texto: TextoDoCanal,
  ordem: OrdemDoCanal,
  parado: z.boolean(),
  podeParar: z.boolean(),
  bloqueio: z.string().min(1).nullable(),
  etapas: z.array(EsquemaEtapaDoCanal).min(1).max(LIMITES.etapasDoCanal),
  criadoEm: Instante,
});
export type PedidoDoCanal = z.infer<typeof EsquemaPedidoDoCanal>;
export const EsquemaFluxoDoCanal = z.object({ id: Id, nome: NomeFluxoDoCanal, ordem: OrdemDoCanal });
export type FluxoDoCanal = z.infer<typeof EsquemaFluxoDoCanal>;
export const EsquemaCanal = z.object({
  membros: z.array(Id).max(LIMITES.membrosDoCanal),
  liderId: Id.nullable(),
  fluxos: z.array(EsquemaFluxoDoCanal).max(LIMITES.fluxosDoCanal),
  pedidos: z.array(EsquemaPedidoDoCanal).max(LIMITES.pedidosPorCanalNaTela),
});
export type Canal = z.infer<typeof EsquemaCanal>;

// --- Tarefas ----------------------------------------------------------------

/**
 * Em `revisao` fica a tarefa cujo turno terminou completo e cujo template pede revisão. O `desfecho`
 * diz por quem ela espera: com `completa`, pelo juiz ou pelo bot revisor; com `revisao_sem_decisao`
 * ou `revisao_sem_acordo`, pela pessoa.
 */
export const EsquemaColunaDaTarefa = z.enum(['backlog', 'pronta', 'rodando', 'revisao', 'falhou', 'concluida']);
export type ColunaDaTarefa = z.infer<typeof EsquemaColunaDaTarefa>;

const TituloTarefa = z.string().trim().min(1).max(LIMITES.tituloTarefa);
const DescricaoTarefa = z.string().max(LIMITES.descricaoTarefa);
/** De 0 a `LIMITES.prioridadeMaxima`; a maior roda primeiro. */
const Prioridade = z.number().int().min(0).max(LIMITES.prioridadeMaxima);
export const PRIORIDADE_PADRAO = 1;

/** Corpo de `POST /v1/ambientes/:id/tarefas`. A tarefa nasce no Backlog. */
export const EsquemaTarefaEntrada = z.object({
  botId: Id,
  /** O papel do bot nesta tarefa; `null` roda só com as instruções do bot. */
  templateId: Id.nullable().default(null),
  titulo: TituloTarefa,
  descricao: DescricaoTarefa.default(''),
  prioridade: Prioridade.default(PRIORIDADE_PADRAO),
});
export type TarefaEntrada = z.infer<typeof EsquemaTarefaEntrada>;

export const EsquemaTarefaEdicao = z
  .object({
    titulo: TituloTarefa.optional(),
    descricao: DescricaoTarefa.optional(),
    prioridade: Prioridade.optional(),
    /** Só antes da primeira tentativa. */
    botId: Id.optional(),
    templateId: Id.nullable().optional(),
  })
  .refine((edicao) => Object.values(edicao).some((valor) => valor !== undefined), { message: 'edição vazia' });
export type TarefaEdicao = z.infer<typeof EsquemaTarefaEdicao>;

/**
 * O que a tarefa já gastou, somado em todas as tentativas dela e nos turnos de revisão (juiz ou bot
 * revisor). A duração é o servidor que mede, em todo turno. O custo e os tokens são o que o motor
 * informou no fim de cada turno: `null` enquanto nenhum turno informou, e a soma só conta os turnos
 * que informaram. O custo é a conta que o motor faz, em dólares: com a chave de API ele acompanha a
 * cobrança, e numa assinatura é uma estimativa do motor, não um valor cobrado. Os tokens de entrada
 * levam também os lidos e os gravados em cache.
 */
export const EsquemaGastoDaTarefa = z.object({
  duracaoMs: z.number().int().nonnegative(),
  custoUsd: z.number().nonnegative().nullable(),
  tokensEntrada: z.number().int().nonnegative().nullable(),
  tokensSaida: z.number().int().nonnegative().nullable(),
});
export type GastoDaTarefa = z.infer<typeof EsquemaGastoDaTarefa>;

/** O gasto da tarefa que ainda não rodou, e o que vale para a tarefa de um servidor anterior ao campo. */
export const GASTO_ZERADO: GastoDaTarefa = { duracaoMs: 0, custoUsd: null, tokensEntrada: null, tokensSaida: null };

/** Identidade permanente do pedido e posição da tarefa. Um repasse manual pode ampliar a sequência. */
export const EsquemaOrigemDoCanal = z.object({
  pedidoId: Id,
  etapa: z.number().int().min(1).max(LIMITES.etapasDoCanal),
  /** O pedido nasceu de um disparo, mesmo depois de apagar a rotina. Ausente nos servidores anteriores. */
  deRotina: z.boolean().optional(),
});

export const EsquemaTarefa = z.object({
  canal: EsquemaOrigemDoCanal.nullable().default(null),
  id: Id,
  ambienteId: Id,
  botId: Id,
  templateId: Id.nullable(),
  titulo: TituloTarefa,
  descricao: DescricaoTarefa,
  prioridade: Prioridade,
  coluna: EsquemaColunaDaTarefa,
  /**
   * Como terminou a última tentativa; `null` antes da primeira e enquanto roda. Em `revisao`, diz
   * também por quem a tarefa espera (ver `EsquemaColunaDaTarefa`).
   */
  desfecho: Rotulo.nullable(),
  tentativas: z.number().int().nonnegative(),
  /** Um servidor anterior ao campo não o manda: o app lê a tarefa como se nada tivesse sido medido. */
  gasto: EsquemaGastoDaTarefa.default(() => ({ ...GASTO_ZERADO })),
  /** Quando entrou em Pronta pela última vez: é o desempate da fila. */
  prontaEm: Instante.nullable(),
  arquivadaEm: Instante.nullable(),
  criadaEm: Instante,
  atualizadaEm: Instante,
  /**
   * A rotina cujo disparo criou a tarefa; `null` na criada pela pessoa e depois que a rotina é
   * apagada. Um servidor anterior ao campo não o manda.
   */
  rotinaId: Id.nullable().default(null),
});
export type Tarefa = z.infer<typeof EsquemaTarefa>;

/** Resposta de `GET /v1/ambientes/:id/tarefas`, da mais antiga para a mais nova. */
export const EsquemaListaTarefas = z.object({ tarefas: z.array(EsquemaTarefa) });
export type ListaTarefas = z.infer<typeof EsquemaListaTarefas>;

/**
 * Resposta paginada de `GET /v1/ambientes/:id/tarefas/arquivadas`, da última arquivada para a mais
 * antiga (`arquivadaEm DESC, id DESC`). O cursor da próxima página é `<arquivadaEm>-<id>` da última
 * tarefa da lista.
 */
export const EsquemaListaTarefasArquivadas = z.object({
  tarefas: z.array(EsquemaTarefa),
  temMais: z.boolean(),
});
export type ListaTarefasArquivadas = z.infer<typeof EsquemaListaTarefasArquivadas>;

/**
 * Corpo de `POST /v1/tarefas/:id/mover`: as colunas para onde a pessoa move. `concluida` só vale
 * para a tarefa que espera por ela em Revisão: é a pessoa aprovando a entrega.
 */
export const EsquemaMovimentoDaTarefa = z.object({
  para: z.enum(['backlog', 'pronta', 'concluida']),
  /** Na aprovação, a tentativa que a pessoa leu. Sem o campo, só se pode aprovar a primeira. */
  tentativa: z.number().int().positive().optional(),
});
export type MovimentoDaTarefa = z.infer<typeof EsquemaMovimentoDaTarefa>;

/** A tentativa em execução que a pessoa viu ao pedir a parada de uma tarefa. */
export const EsquemaParadaDaTarefa = z.object({
  tentativa: z.number().int().positive(),
});
export type ParadaDaTarefa = z.infer<typeof EsquemaParadaDaTarefa>;

export const EsquemaPassagemDaTarefa = z.object({
  id: Id,
  tarefaId: Id,
  /** Ordem dentro da tarefa, a partir de 1. */
  seq: z.number().int().positive(),
  /** `null` na passagem que cria a tarefa. */
  de: EsquemaColunaDaTarefa.nullable(),
  /**
   * Igual a `de` na passagem que não muda de coluna: em `revisao`, é o registro de que a decisão
   * subiu à pessoa.
   */
  para: EsquemaColunaDaTarefa,
  causa: Rotulo,
  /** A resposta da tentativa, nas passagens que entram ou saem de `rodando`. */
  mensagemId: Id.nullable(),
  /**
   * O que a revisão disse: o motivo do juiz ou do bot revisor, ou por que a decisão subiu à pessoa.
   * O motivo da revisão é texto de um modelo. `null` nas outras passagens; um servidor anterior a
   * este campo não o manda.
   */
  nota: z.string().max(LIMITES.notaDaPassagem).nullable().default(null),
  criadaEm: Instante,
});
export type PassagemDaTarefa = z.infer<typeof EsquemaPassagemDaTarefa>;

/** Resposta de `GET /v1/tarefas/:id/passagens`, em ordem crescente de `seq`. */
export const EsquemaListaPassagens = z.object({ passagens: z.array(EsquemaPassagemDaTarefa) });
export type ListaPassagens = z.infer<typeof EsquemaListaPassagens>;

/** Resposta de `GET /v1/esteira`. Parada, nenhuma tarefa em Pronta começa. */
export const EsquemaEsteira = z.object({ andando: z.boolean() });
export type Esteira = z.infer<typeof EsquemaEsteira>;

// --- Pendências ("Precisa de você") -----------------------------------------

/**
 * Os tipos de pendência que o servidor conhece hoje. No contrato o tipo é texto, como o desfecho de
 * uma tarefa: um tipo novo no servidor não invalida a lista num cliente antigo, que ignora o que
 * não conhece.
 */
export const TIPOS_DE_PENDENCIA = {
  /** Um pedido de aprovação à espera da decisão. */
  aprovacao: 'aprovacao',
  /** A esteira não despacha nada até alguém a retomar. */
  esteiraParada: 'esteira_parada',
  /** Uma tarefa em Revisão que espera a pessoa: a revisão não decidiu, ou reprovou vezes demais. */
  revisao: 'revisao',
  /** Uma tarefa em Falhou: só a pessoa a manda de novo, a devolve ao Backlog ou a arquiva. */
  falhou: 'falhou',
} as const;
export type TipoDePendencia = (typeof TIPOS_DE_PENDENCIA)[keyof typeof TIPOS_DE_PENDENCIA];

/**
 * Em Revisão, o desfecho da tarefa que ainda espera a revisão (juiz ou bot revisor). Com qualquer
 * outro, também um que o cliente não conhece, a tarefa espera a pessoa.
 */
export const DESFECHO_QUE_ESPERA_O_JUIZ = 'completa';

/**
 * A pendência que uma tarefa é, ou `null` se ela não espera a pessoa. É a regra com que o servidor
 * monta `GET /v1/pendencias`, e com que o app mantém a lista em dia a cada `tarefa_salva`. A tabela
 * `casos/pendencia-da-tarefa.json` a descreve para os dois lados.
 */
export function pendenciaDaTarefa(tarefa: Pick<Tarefa, 'coluna' | 'desfecho' | 'arquivadaEm'>): 'revisao' | 'falhou' | null {
  if (tarefa.arquivadaEm !== null) return null;
  if (tarefa.coluna === 'falhou') return TIPOS_DE_PENDENCIA.falhou;
  if (tarefa.coluna === 'revisao' && tarefa.desfecho !== DESFECHO_QUE_ESPERA_O_JUIZ) return TIPOS_DE_PENDENCIA.revisao;
  return null;
}

/**
 * Algo que só anda quando a pessoa age. Leva o tipo, desde quando espera e os ids de onde está, os
 * que houver: o resumo do pedido e o título da tarefa não vêm aqui, e o app os tira do que já
 * guarda. A lista não decide nada: aprovar continua só no cartão, e a entrega, só na tarefa.
 * - `aprovacao`: `aprovacaoId` e `botId`; `tarefaId` e `ambienteId`, se o pedido é de uma tarefa.
 * - `revisao` e `falhou`: `tarefaId`, `ambienteId` e `botId`.
 * - `esteira_parada`: só o tipo e o momento.
 */
export const EsquemaPendencia = z.object({
  tipo: Rotulo,
  desde: Instante,
  botId: Id.nullable(),
  tarefaId: Id.nullable(),
  ambienteId: Id.nullable(),
  aprovacaoId: Id.nullable(),
});
export type Pendencia = z.infer<typeof EsquemaPendencia>;

/**
 * Resposta de `GET /v1/pendencias`: os pedidos de aprovação, a esteira parada, as tarefas em
 * Revisão que esperam a pessoa e as tarefas em Falhou, nessa ordem, e em cada tipo da que espera há
 * mais tempo em diante. `temMais` diz que a lista passou de `LIMITES.pendenciasNaLista` e foi cortada.
 */
export const EsquemaListaPendencias = z.object({ pendencias: z.array(EsquemaPendencia), temMais: z.boolean() });
export type ListaPendencias = z.infer<typeof EsquemaListaPendencias>;

// --- Rotinas ----------------------------------------------------------------

/**
 * De quanto em quanto tempo uma rotina dispara. `de_hora_em_hora`, no minuto escolhido de cada hora;
 * `todo_dia`, `dias_uteis` (de segunda a sexta) e `toda_semana`, na hora e no minuto escolhidos, no
 * fuso da rotina. Não há cron: o intervalo mínimo é uma hora.
 */
export const FREQUENCIAS_DE_ROTINA = ['de_hora_em_hora', 'todo_dia', 'dias_uteis', 'toda_semana'] as const;
export type FrequenciaDeRotina = (typeof FREQUENCIAS_DE_ROTINA)[number];
/** O que o servidor aceita gravar. */
export const EsquemaFrequenciaDeRotina = z.enum(FREQUENCIAS_DE_ROTINA);

/**
 * O nome de um fuso da IANA. Só o formato: quem diz se ele existe é o servidor, com o mesmo `Intl`
 * que calcula o horário (`horario.ts`).
 */
const Fuso = z.string().regex(/^[A-Za-z][A-Za-z0-9_+-]*(\/[A-Za-z0-9_+-]+)*$/).max(LIMITES.fuso);
const Hora = z.number().int().min(0).max(23);
const Minuto = z.number().int().min(0).max(59);
/** De 0, domingo, a 6, sábado, como `Date.getDay`. Só vale em `toda_semana`. */
const DiaDaSemana = z.number().int().min(0).max(6);

/**
 * O horário tem de fechar: `toda_semana` pede o dia da semana, e as outras frequências não o têm.
 * Vale para a entrada e para a rotina depois de uma edição, que o servidor confere de novo.
 */
export function horarioCompleto(horario: { frequencia: string; diaDaSemana: number | null }): boolean {
  return (horario.frequencia === 'toda_semana') === (horario.diaDaSemana !== null);
}

/**
 * Corpo de `POST /v1/rotinas`: o horário e o molde da tarefa que cada disparo cria em Pronta. A
 * rotina nasce desligada: só a pessoa liga, depois de ver a tarefa pelo "rodar agora".
 */
export const EsquemaRotinaEntrada = z
  .object({
    ambienteId: Id,
    botId: Id,
    templateId: Id.nullable().default(null),
    titulo: TituloTarefa,
    descricao: DescricaoTarefa.default(''),
    prioridade: Prioridade.default(PRIORIDADE_PADRAO),
    frequencia: EsquemaFrequenciaDeRotina,
    /** Ignorada em `de_hora_em_hora`. */
    hora: Hora.default(0),
    minuto: Minuto.default(0),
    diaDaSemana: DiaDaSemana.nullable().default(null),
    fuso: Fuso,
  })
  .refine(horarioCompleto, { message: 'o dia da semana vale só, e sempre, em toda_semana', path: ['diaDaSemana'] });
export type RotinaEntrada = z.infer<typeof EsquemaRotinaEntrada>;

/** Corpo de `PATCH /v1/rotinas/:id`. Ligar e desligar também são edição: `ligada`. */
export const EsquemaRotinaEdicao = z
  .object({
    ambienteId: Id.optional(),
    botId: Id.optional(),
    templateId: Id.nullable().optional(),
    titulo: TituloTarefa.optional(),
    descricao: DescricaoTarefa.optional(),
    prioridade: Prioridade.optional(),
    frequencia: EsquemaFrequenciaDeRotina.optional(),
    hora: Hora.optional(),
    minuto: Minuto.optional(),
    diaDaSemana: DiaDaSemana.nullable().optional(),
    fuso: Fuso.optional(),
    ligada: z.boolean().optional(),
  })
  .refine((edicao) => Object.values(edicao).some((valor) => valor !== undefined), { message: 'edição vazia' });
export type RotinaEdicao = z.infer<typeof EsquemaRotinaEdicao>;

export const EsquemaRotina = z.object({
  id: Id,
  ambienteId: Id,
  botId: Id,
  templateId: Id.nullable(),
  titulo: TituloTarefa,
  descricao: DescricaoTarefa,
  prioridade: Prioridade,
  /** Texto, não enum, como a revisão do template: uma frequência nova não invalida a rotina num cliente antigo. */
  frequencia: Rotulo,
  hora: Hora,
  minuto: Minuto,
  diaDaSemana: DiaDaSemana.nullable(),
  fuso: Fuso,
  ligada: z.boolean(),
  /** O próximo horário em que a rotina dispara; `null` com ela desligada. */
  proximoDisparo: Instante.nullable(),
  criadaEm: Instante,
  atualizadaEm: Instante,
});
export type Rotina = z.infer<typeof EsquemaRotina>;

/** Resposta de `GET /v1/rotinas`, da mais antiga para a mais nova. */
export const EsquemaListaRotinas = z.object({ rotinas: z.array(EsquemaRotina) });
export type ListaRotinas = z.infer<typeof EsquemaListaRotinas>;

/**
 * Como terminou um disparo. `criada`: a tarefa nasceu em Pronta. `pulada`: a tarefa não nasceu, e
 * `causa` diz por quê. `perdida`: o horário passou com o servidor fora, e nada rodou.
 */
export const RESULTADOS_DE_EXECUCAO = { criada: 'criada', pulada: 'pulada', perdida: 'perdida' } as const;

/** De onde veio um disparo: o horário da rotina ou o "rodar agora" da pessoa. */
export const ORIGENS_DE_EXECUCAO = { horario: 'horario', agora: 'agora' } as const;

/** O registro de um disparo, do horário ou do "rodar agora". */
export const EsquemaExecucaoDeRotina = z.object({
  id: Id,
  rotinaId: Id,
  /** O horário do disparo; no "rodar agora", o momento do pedido. */
  momento: Instante,
  /** Texto, não enum: ver `ORIGENS_DE_EXECUCAO`. */
  origem: Rotulo,
  /** Texto, não enum: ver `RESULTADOS_DE_EXECUCAO`. */
  resultado: Rotulo,
  /** Por que a tarefa não nasceu, num `pulada`; `null` nos outros. Vocabulário que pode crescer. */
  causa: Rotulo.nullable(),
  /** A tarefa criada; `null` se não nasceu nenhuma, ou se ela não existe mais. */
  tarefaId: Id.nullable(),
  criadaEm: Instante,
});
export type ExecucaoDeRotina = z.infer<typeof EsquemaExecucaoDeRotina>;

/** Resposta de `GET /v1/rotinas/:id/execucoes`, da mais nova para a mais antiga, até `LIMITES.execucoesPorRotina`. */
export const EsquemaListaExecucoes = z.object({ execucoes: z.array(EsquemaExecucaoDeRotina) });
export type ListaExecucoes = z.infer<typeof EsquemaListaExecucoes>;

// --- Integração com serviços do Google --------------------------------------

/** Operações tipadas aceitas pelo conector isolado do Google, separadas por modo. */
export const OPERACOES_GOOGLE = {
  gmail: { leitura: ['listar'], escrita: ['enviar'] },
  calendar: { leitura: ['listar_eventos'], escrita: ['criar_evento', 'editar_evento'] },
  drive: { leitura: ['listar'], escrita: ['compartilhar'] },
  docs: { leitura: ['ler'], escrita: ['editar'] },
  slides: { leitura: ['ler'], escrita: ['editar'] },
  sheets: { leitura: ['ler'], escrita: ['editar'] },
} as const;

export const EsquemaEstadoServicoGoogle = z.object({
  servico: EsquemaServicoGoogle,
  nome: z.string().min(1).max(60),
  leituraConcedida: z.boolean(),
  escritaConcedida: z.boolean(),
  escopoLeitura: z.string().min(1).max(200),
  escopoEscrita: z.string().min(1).max(200),
  descricaoLeitura: z.string().min(1).max(240),
  descricaoEscrita: z.string().min(1).max(240),
});
export type EstadoServicoGoogle = z.infer<typeof EsquemaEstadoServicoGoogle>;

/** Estado da conexão Google do servidor (`GET /v1/integracoes/google`). Nunca leva tokens. */
export const EsquemaIntegracaoGoogle = z.object({
  conectada: z.boolean(),
  oauthConfigurado: z.boolean(),
  versaoConexao: z.number().int().nonnegative(),
  contaRotulo: z.string().min(1).max(120).nullable(),
  conectadaEm: Instante.nullable(),
  servicosConectados: z.number().int().nonnegative(),
  servicos: z.array(EsquemaEstadoServicoGoogle),
});
export type IntegracaoGoogle = z.infer<typeof EsquemaIntegracaoGoogle>;

export const EsquemaSolicitacaoServicoGoogle = z.object({
  servico: EsquemaServicoGoogle,
  leitura: z.boolean(),
  escrita: z.boolean(),
});
export type SolicitacaoServicoGoogle = z.infer<typeof EsquemaSolicitacaoServicoGoogle>;

/** Corpo de `POST /v1/integracoes/google/oauth/iniciar`: quais serviços e modos pedir no consentimento. */
export const EsquemaInicioOAuthGoogle = z
  .object({
    servicos: z.array(EsquemaSolicitacaoServicoGoogle).min(1).max(SERVICOS_GOOGLE.length),
    redirectUri: z.string().trim().min(1).max(512),
  })
  .refine((dados) => dados.servicos.some((item) => item.leitura || item.escrita), {
    message: 'selecione ao menos uma permissão de leitura ou escrita',
  });
export type InicioOAuthGoogle = z.infer<typeof EsquemaInicioOAuthGoogle>;

export const EsquemaRespostaInicioOAuthGoogle = z.object({
  urlAutorizacao: z.string().min(1).max(4096),
  estado: z.string().min(16).max(128),
  escoposSolicitados: z.array(z.string().min(1).max(200)),
  expiraEm: Instante,
});
export type RespostaInicioOAuthGoogle = z.infer<typeof EsquemaRespostaInicioOAuthGoogle>;

/** Corpo de `POST /v1/integracoes/google/oauth/concluir`. Leva o código OAuth de uso único. */
export const EsquemaConclusaoOAuthGoogle = z.object({
  codigo: z.string().trim().min(4).max(2048),
  estado: z.string().trim().min(16).max(128),
});
export type ConclusaoOAuthGoogle = z.infer<typeof EsquemaConclusaoOAuthGoogle>;

export const EsquemaDesconexaoGoogle = z.object({
  desconectada: z.boolean(),
  revogacaoRemota: z.boolean(),
  aprovacoesExpiradas: z.number().int().nonnegative(),
});
export type DesconexaoGoogle = z.infer<typeof EsquemaDesconexaoGoogle>;

export const EsquemaPermissaoGoogleDoBot = z.object({
  servico: EsquemaServicoGoogle,
  leitura: z.boolean(),
  escrita: z.boolean(),
});
export type PermissaoGoogleDoBot = z.infer<typeof EsquemaPermissaoGoogleDoBot>;

export const EsquemaPermissoesGoogleDoBot = z.object({
  botId: Id,
  permissoes: z.array(EsquemaPermissaoGoogleDoBot),
});
export type PermissoesGoogleDoBot = z.infer<typeof EsquemaPermissoesGoogleDoBot>;

export const EsquemaAtualizarPermissoesGoogleDoBot = z.object({
  permissoes: z.array(EsquemaSolicitacaoServicoGoogle).min(1).max(SERVICOS_GOOGLE.length),
});
export type AtualizarPermissoesGoogleDoBot = z.infer<typeof EsquemaAtualizarPermissoesGoogleDoBot>;

export const EsquemaParametroGoogle = z.object({
  chave: z.string().trim().min(1).max(64).regex(/^[a-zA-Z0-9_.-]+$/),
  valor: z.string().max(4000),
});
export type ParametroGoogle = z.infer<typeof EsquemaParametroGoogle>;

/** Corpo de `POST /v1/bots/:id/integracoes/google/executar`: operação tipada pelo conector isolado. */
export const EsquemaOperacaoGoogle = z.object({
  servico: EsquemaServicoGoogle,
  modo: z.enum(['leitura', 'escrita']),
  operacao: z.string().regex(/^[a-z][a-z0-9_]{0,39}$/),
  destino: z.string().trim().min(1).max(LIMITES.destinoGoogle),
  resumoAcao: z.string().trim().min(1).max(LIMITES.resumoAprovacao).optional(),
  aprovacaoId: Id.optional(),
  parametros: z.array(EsquemaParametroGoogle).max(LIMITES.parametrosGoogle).optional(),
});
export type OperacaoGoogle = z.infer<typeof EsquemaOperacaoGoogle>;

export const EsquemaAprovacaoGoogle = z.object({
  id: Id,
  botId: Id,
  versaoConexao: z.number().int().nonnegative(),
  servico: EsquemaServicoGoogle,
  operacao: z.string().min(1).max(40),
  destino: z.string().min(1).max(LIMITES.destinoGoogle),
  resumo: z.string().min(1).max(LIMITES.resumoAprovacao),
  estado: z.enum(['pendente', 'aprovada', 'negada', 'consumida', 'expirada']),
  criadaEm: Instante,
  expiraEm: Instante,
  resolvidaEm: Instante.nullable(),
});
export type AprovacaoGoogle = z.infer<typeof EsquemaAprovacaoGoogle>;

export const EsquemaListaAprovacoesGoogle = z.object({
  aprovacoes: z.array(EsquemaAprovacaoGoogle),
});
export type ListaAprovacoesGoogle = z.infer<typeof EsquemaListaAprovacoesGoogle>;

export const EsquemaResultadoOperacaoGoogle = z.object({
  estado: z.enum(['executada', 'aguardando_aprovacao']),
  resumo: z.string().min(1).max(LIMITES.resumoAprovacao),
  aprovacao: EsquemaAprovacaoGoogle.optional(),
});
export type ResultadoOperacaoGoogle = z.infer<typeof EsquemaResultadoOperacaoGoogle>;

// --- Eventos (GET /v1/eventos, text/event-stream) ---------------------------

/**
 * Cada evento chega como `event: evento`, com um `id` e este objeto em `data`.
 * Para retomar, o app reconecta com o cabeçalho `Last-Event-ID` e recebe o que perdeu.
 * Numa conexão sem esse cabeçalho, o primeiro `event: ping` traz o `id` do ponto atual.
 * `ressincronizar` avisa que o app perdeu eventos e deve buscar listas e mensagens de novo.
 *
 * Em `texto`, `posicao` é o tamanho que a mensagem já tinha antes do trecho. Quem buscou a
 * mensagem em andamento junta os trechos sem repetir: ignora o que já tem e, se houver
 * um buraco, busca de novo.
 */
export const EsquemaEvento = z.discriminatedUnion('tipo', [
  z.object({ tipo: z.literal('turno_iniciado'), botId: Id, mensagemId: Id }),
  z.object({
    tipo: z.literal('texto'),
    botId: Id,
    mensagemId: Id,
    posicao: z.number().int().nonnegative(),
    trecho: z.string(),
  }),
  z.object({ tipo: z.literal('turno_terminado'), botId: Id, mensagem: EsquemaMensagem }),
  z.object({ tipo: z.literal('bot_salvo'), bot: EsquemaBot }),
  z.object({ tipo: z.literal('aprovacao_pedida'), aprovacao: EsquemaAprovacao }),
  /** A aprovação saiu de `pendente`: alguém decidiu, o prazo venceu ou o turno acabou. */
  z.object({ tipo: z.literal('aprovacao_resolvida'), aprovacao: EsquemaAprovacao }),
  /** Uma ação externa Google aguarda aprovação humana. */
  z.object({ tipo: z.literal('google_aprovacao_pedida'), aprovacao: EsquemaAprovacaoGoogle }),
  /** Uma aprovação externa Google foi decidida, consumida ou expirada. */
  z.object({ tipo: z.literal('google_aprovacao_resolvida'), aprovacao: EsquemaAprovacaoGoogle }),
  z.object({ tipo: z.literal('template_salvo'), template: EsquemaTemplate }),
  z.object({ tipo: z.literal('template_apagado'), templateId: Id }),
  z.object({ tipo: z.literal('ambiente_salvo'), ambiente: EsquemaAmbiente }),
  z.object({ tipo: z.literal('ambiente_apagado'), ambienteId: Id }),
  /** Criação, edição, movimento, arquivamento, despacho e fim de turno de uma tarefa. */
  z.object({ tipo: z.literal('tarefa_salva'), tarefa: EsquemaTarefa }),
  // O turno de uma tarefa tem eventos próprios: com os da conversa, um cliente sem quadro poria a
  // resposta da tarefa na conversa do bot.
  z.object({ tipo: z.literal('tarefa_turno_iniciado'), tarefaId: Id, botId: Id, mensagemId: Id }),
  z.object({
    tipo: z.literal('tarefa_texto'),
    tarefaId: Id,
    mensagemId: Id,
    posicao: z.number().int().nonnegative(),
    trecho: z.string(),
  }),
  z.object({ tipo: z.literal('tarefa_turno_terminado'), tarefaId: Id, mensagem: EsquemaMensagem }),
  z.object({ tipo: z.literal('esteira_mudou'), andando: z.boolean() }),
  /** Criação, edição, ligar e desligar e cada disparo, que muda o próximo horário. */
  z.object({ tipo: z.literal('rotina_salva'), rotina: EsquemaRotina }),
  z.object({ tipo: z.literal('rotina_apagada'), rotinaId: Id }),
  z.object({ tipo: z.literal('ressincronizar') }),
]);
export type Evento = z.infer<typeof EsquemaEvento>;
