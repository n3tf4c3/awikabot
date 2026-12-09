import { EsquemaAvisoDoDispositivo, EsquemaBot } from '@awikabot/core';

/** Como terminou a tentativa de deixar o aparelho pronto para receber aviso com o app fechado. */
export type SituacaoDoAviso =
  /** O app foi montado sem projeto na conta Expo: o serviço de push não tem como dar um endereço. */
  | 'sem_projeto'
  /** Simulador ou emulador: não recebem aviso push. */
  | 'sem_aparelho'
  /** A pessoa não deixou o app mostrar avisos, e o servidor esqueceu o endereço deste aparelho. */
  | 'sem_permissao'
  /** A pessoa não deixou o app mostrar avisos, e o servidor não confirmou que esqueceu o endereço: tenta de novo. */
  | 'esquecer_pendente'
  | 'registrado'
  /** O serviço de push ou o servidor não responderam como deviam; tenta de novo na próxima abertura. */
  | 'falhou';

export type Permissao = 'granted' | 'denied' | 'undetermined';

/** O que o fluxo usa do sistema e do servidor. Na tela vem do `expo-notifications`; no teste, de mentira. */
export interface RecursosDoAviso {
  /** O id do projeto na conta Expo, que o serviço de push exige; \`null\` quando o app não tem projeto. */
  projetoExpo: string | null;
  ehAparelho: boolean;
  /** Prepara o que o sistema pede antes de perguntar, como o canal de avisos do Android. */
  preparar(): Promise<void>;
  permissao(): Promise<Permissao>;
  pedirPermissao(): Promise<Permissao>;
  /** O endereço de aviso deste aparelho, que o serviço de push da Expo entrega. */
  obterEndereco(projetoExpo: string): Promise<string>;
  registrar(endereco: string): Promise<void>;
  /** Pede ao servidor que esqueça o endereço deste aparelho. Vale também quando não havia nenhum. */
  esquecer(): Promise<void>;
}

/**
 * Deixa o aparelho pronto para receber o aviso de pedido de aprovação com o app fechado: pede a
 * permissão, se ainda não foi pedida, pega o endereço no serviço de push da Expo e o entrega ao
 * servidor. Roda a cada abertura do app com sessão e a cada volta a ele, porque o endereço e a
 * permissão podem mudar. Sem permissão, pede ao servidor que esqueça o endereço que este aparelho
 * tenha deixado antes: quem tirou a permissão nos ajustes não deve continuar recebendo avisos pela
 * Expo. Nunca rejeita: sem aviso, o app funciona como antes, com os pedidos à vista só com ele aberto.
 */
export async function prepararAviso(recursos: RecursosDoAviso): Promise<SituacaoDoAviso> {
  if (recursos.projetoExpo === null) return 'sem_projeto';
  if (!recursos.ehAparelho) return 'sem_aparelho';
  try {
    await recursos.preparar();
    let permissao = await recursos.permissao();
    // Só pergunta quem ainda não respondeu: depois de um "não", quem muda é a pessoa, nos ajustes.
    if (permissao === 'undetermined') permissao = await recursos.pedirPermissao();
    if (permissao !== 'granted') {
      try {
        await recursos.esquecer();
        return 'sem_permissao';
      } catch {
        return 'esquecer_pendente';
      }
    }
    const endereco = await recursos.obterEndereco(recursos.projetoExpo);
    const lido = EsquemaAvisoDoDispositivo.safeParse({ endereco });
    if (!lido.success) return 'falhou';
    await recursos.registrar(lido.data.endereco);
    return 'registrado';
  } catch {
    return 'falhou';
  }
}

/** Como terminou a tentativa de desligar o aviso no aparelho, no despareamento. */
export type DesligamentoDoAviso = 'desligado' | 'sem_projeto' | 'sem_aparelho' | 'falhou';

/** O que o despareamento usa do sistema. Na tela vem do `expo-notifications`; no teste, de mentira. */
export interface RecursosParaDesligar {
  projetoExpo: string | null;
  ehAparelho: boolean;
  /** Desfaz o registro deste aparelho no serviço de push (`unregisterForNotificationsAsync`). */
  desligar(): Promise<void>;
}

/**
 * Desliga o aviso push no próprio aparelho, sem depender do servidor: o endereço que ele tinha
 * deixa de valer no serviço de push. Sem projeto na conta Expo ou fora de um aparelho, o app nunca
 * registrou um endereço, e não há o que desligar. Nunca rejeita. No pareamento seguinte, a
 * preparação do aviso registra o aparelho de novo.
 */
export async function desligarAvisoNoAparelho(recursos: RecursosParaDesligar): Promise<DesligamentoDoAviso> {
  if (recursos.projetoExpo === null) return 'sem_projeto';
  if (!recursos.ehAparelho) return 'sem_aparelho';
  try {
    await recursos.desligar();
    return 'desligado';
  } catch {
    return 'falhou';
  }
}

/**
 * O bot da conversa que o toque num aviso abre. O que vem no aviso passou por terceiros: só vale um
 * id no formato do contrato, e o resto é ignorado.
 */
export function botDoAviso(dados: unknown): string | null {
  if (typeof dados !== 'object' || dados === null) return null;
  const lido = EsquemaBot.shape.id.safeParse((dados as { botId?: unknown }).botId);
  return lido.success ? lido.data : null;
}

/**
 * A tarefa de um aviso da Revisão ("<bot> espera a sua revisão"), que leva o id do bot e o da
 * tarefa. O aviso de pedido não leva tarefa. Mesma regra de `botDoAviso`: só um id no formato vale.
 */
export function tarefaDoAviso(dados: unknown): string | null {
  if (typeof dados !== 'object' || dados === null) return null;
  const lido = EsquemaBot.shape.id.safeParse((dados as { tarefaId?: unknown }).tarefaId);
  return lido.success ? lido.data : null;
}

/** O que fazer com o toque num aviso. */
export type DestinoDoAviso =
  | { tipo: 'abrir'; botId: string }
  /** Aviso da Revisão: o celular não tem quadro, e a tarefa aparece na lista "Precisa de você". */
  | { tipo: 'pendencias' }
  /** O aviso é de um bot que a sessão atual não conhece: de outro servidor, pareado antes, ou de um bot que sumiu. */
  | { tipo: 'indisponivel' }
  | { tipo: 'ignorar' };

/**
 * Confere o toque num aviso contra os bots da sessão atual. O aviso não diz de qual servidor veio:
 * depois de parear com outro, um toque antigo abriria uma conversa que não existe ali.
 */
export function destinoDoAviso(dados: unknown, botsDaSessao: readonly string[]): DestinoDoAviso {
  const botId = botDoAviso(dados);
  if (botId === null) return { tipo: 'ignorar' };
  if (!botsDaSessao.includes(botId)) return { tipo: 'indisponivel' };
  return tarefaDoAviso(dados) === null ? { tipo: 'abrir', botId } : { tipo: 'pendencias' };
}
