import Constants from 'expo-constants';
import * as Device from 'expo-device';
import * as Notifications from 'expo-notifications';
import { AndroidImportance } from 'expo-notifications';
import { router } from 'expo-router';
import { useEffect, useRef } from 'react';
import { Alert, AppState, Platform } from 'react-native';

import {
  botDoAviso,
  desligarAvisoNoAparelho,
  destinoDoAviso,
  prepararAviso,
  tarefaDoAviso,
  type DesligamentoDoAviso,
  type Permissao,
  type RecursosDoAviso,
} from '@/lib/aviso-push';
import { criarRecarga } from '@/lib/recarga';
import type { Sessao } from '@/lib/sessao';
import { api } from '@/servicos';

/** O canal do Android em que o servidor manda o aviso; o mesmo nome do lado dele (`CANAL_DE_APROVACOES`). */
const CANAL_DE_APROVACOES = 'aprovacoes';

// Com o app aberto, o pedido já aparece no cartão da conversa e na lista de bots: o aviso não
// aparece por cima. Ele serve para o app fechado ou em segundo plano.
Notifications.setNotificationHandler({
  handleNotification: async () => ({ shouldShowBanner: false, shouldShowList: false, shouldPlaySound: false, shouldSetBadge: false }),
});

/** O projeto na conta Expo, que o build grava na configuração; sem ele, não há aviso push. */
function projetoExpo(): string | null {
  const id: unknown = Constants.expoConfig?.extra?.eas?.projectId ?? Constants.easConfig?.projectId;
  return typeof id === 'string' && id !== '' ? id : null;
}

function comoPermissao(status: string): Permissao {
  return status === 'granted' || status === 'denied' ? status : 'undetermined';
}

/** O que vem do sistema. O que fala com o servidor é montado por sessão, em `useAvisoPush`. */
const doSistema: Omit<RecursosDoAviso, 'registrar' | 'esquecer'> = {
  projetoExpo: projetoExpo(),
  ehAparelho: Device.isDevice,
  async preparar() {
    // No Android, a pergunta da permissão só aparece depois de existir um canal.
    if (Platform.OS === 'android') {
      await Notifications.setNotificationChannelAsync(CANAL_DE_APROVACOES, {
        name: 'Pedidos de aprovação',
        importance: AndroidImportance.HIGH,
      });
    }
  },
  permissao: async () => comoPermissao((await Notifications.getPermissionsAsync()).status),
  pedirPermissao: async () => comoPermissao((await Notifications.requestPermissionsAsync()).status),
  obterEndereco: async (projectId) => (await Notifications.getExpoPushTokenAsync({ projectId })).data,
};

/**
 * Desliga o aviso push neste aparelho: o despareamento chama depois de a sessão sair, para o aviso
 * parar de chegar mesmo quando o servidor não respondeu à revogação.
 */
export function desligarAvisoDoAparelho(): Promise<DesligamentoDoAviso> {
  return desligarAvisoNoAparelho({
    projetoExpo: doSistema.projetoExpo,
    ehAparelho: doSistema.ehAparelho,
    desligar: () => Notifications.unregisterForNotificationsAsync(),
  });
}

/**
 * Liga o aviso push à sessão: a cada sessão aberta e a cada volta ao app, deixa o aparelho pronto
 * para receber o aviso de pedido de aprovação, ou, sem permissão, tira o endereço do servidor; e o
 * toque num aviso abre a conversa do bot que pede, ou, no aviso da Revisão, a lista "Precisa de
 * você". Sem sessão, nada.
 */
export function useAvisoPush(sessao: Sessao | null): void {
  useEffect(() => {
    if (sessao === null) return;
    // Só a sessão que começou a preparação fala com o servidor: trocada a sessão, o que ainda estava
    // em curso não registra nem esquece nada na seguinte.
    let encerrada = false;
    const daSessao = <T>(pedido: () => Promise<T>): Promise<T> => (encerrada ? Promise.reject(new Error('a sessão acabou')) : pedido());
    const recursos: RecursosDoAviso = {
      ...doSistema,
      // Pegar o endereço registra o aparelho no serviço de push: depois de um despareamento, que o
      // desliga, a preparação da sessão que acabou não o liga de novo.
      obterEndereco: (projectId) => daSessao(() => doSistema.obterEndereco(projectId)),
      registrar: (endereco) => daSessao(() => api.registrarAviso({ endereco })),
      esquecer: () => daSessao(() => api.esquecerAviso()),
    };
    // Se o servidor não confirma que esqueceu o endereço, a recarga tenta de novo, com espera crescente.
    const recarga = criarRecarga({
      serializar: true,
      carregar: async () => {
        if ((await prepararAviso(recursos)) === 'esquecer_pendente') throw new Error('o servidor não esqueceu o endereço');
      },
    });
    recarga.pedir();
    // A permissão pode ter mudado nos ajustes do sistema enquanto o app estava fora da tela.
    const estadoDoApp = AppState.addEventListener('change', (estado) => {
      if (estado === 'active') recarga.pedir();
    });
    return () => {
      encerrada = true;
      recarga.parar();
      estadoDoApp.remove();
    };
  }, [sessao]);

  const resposta = Notifications.useLastNotificationResponse();
  const tratada = useRef<string | null>(null);
  useEffect(() => {
    if (sessao === null || !resposta) return;
    const id = resposta.notification.request.identifier;
    if (tratada.current === id) return;
    tratada.current = id;
    const dados = resposta.notification.request.content.data;
    const botId = botDoAviso(dados);
    if (botId === null) return;
    const abrir = (alvo: string): void => router.push({ pathname: '/bots/[id]', params: { id: alvo } });
    const abrirPendencias = (): void => router.push('/pendencias');
    const daRevisao = tarefaDoAviso(dados) !== null;
    // O aviso pode ser de outro servidor, pareado antes desta sessão: só abre a conversa de um bot
    // que esta sessão conhece. Sem a lista, abre como antes, e a conversa mostra o erro. Trocada a
    // sessão no meio da busca, o resultado não vale mais.
    let valida = true;
    api.listarBots().then(
      ({ bots }) => {
        if (!valida) return;
        const destino = destinoDoAviso(dados, bots.map((bot) => bot.id));
        if (destino.tipo === 'abrir') abrir(destino.botId);
        else if (destino.tipo === 'pendencias') abrirPendencias();
        else if (destino.tipo === 'indisponivel') {
          Alert.alert('Conversa indisponível', 'Este aviso é de uma conversa que não está no servidor pareado agora.');
        }
      },
      () => {
        if (!valida) return;
        if (daRevisao) abrirPendencias();
        else abrir(botId);
      },
    );
    return () => {
      valida = false;
    };
  }, [sessao, resposta]);
}
