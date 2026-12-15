import { Stack, useRouter } from 'expo-router';
import { useState } from 'react';
import { ActivityIndicator, Alert, FlatList, Pressable, RefreshControl, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { Bot } from '@awikabot/core';

import { Aviso } from '@/components/Aviso';
import { Botao } from '@/components/Botao';
import { BotaoCabecalho } from '@/components/BotaoCabecalho';
import { desligarAvisoDoAparelho } from '@/hooks/use-aviso-push';
import { useListaBots } from '@/hooks/use-lista-bots';
import { usePendencias } from '@/hooks/use-pendencias';
import { useSessao } from '@/hooks/use-sessao';
import { rotuloDaSituacao, situacaoDoBot, type SituacaoDoBot } from '@/lib/aprovacoes';
import { resumoDosServicosDoBot } from '@/lib/google';
import { desparearAparelho } from '@/lib/pareamento';
import { useSelecao } from '@/provedores/dados';
import { api, guardaSessao } from '@/servicos';
import { cores, espaco } from '@/tema';

function confirmarDespareamento(servidor: string, aoConfirmar: () => void): void {
  Alert.alert(
    'Desparear este aparelho?',
    `O app vai esquecer o servidor ${servidor} e o acesso guardado aqui, e pedir ao servidor que deixe de aceitá-lo. Para voltar, será preciso um novo código de pareamento.`,
    [
      { text: 'Cancelar', style: 'cancel' },
      { text: 'Desparear', style: 'destructive', onPress: aoConfirmar },
    ],
  );
}

function LinhaBot({ bot, situacao, aoAbrir }: { bot: Bot; situacao: SituacaoDoBot | null; aoAbrir: (id: string) => void }) {
  const rotulo = situacao === null ? null : rotuloDaSituacao(situacao);
  const googleResumo = resumoDosServicosDoBot(bot.servicosGoogle);
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Conversar com ${bot.nome}${rotulo === null ? '' : `, ${rotulo}`}`}
      onPress={() => aoAbrir(bot.id)}
      style={({ pressed }) => [estilos.linha, pressed && estilos.linhaPressionada]}>
      <Text style={estilos.nome} numberOfLines={1}>
        {bot.nome}
      </Text>
      {bot.modelo !== null ? (
        <Text style={estilos.detalhe} numberOfLines={1}>
          {bot.modelo}
        </Text>
      ) : null}
      {googleResumo !== null ? (
        <Text style={estilos.detalhe} numberOfLines={1}>
          {googleResumo}
        </Text>
      ) : null}
      {rotulo !== null ? (
        <Text style={[estilos.detalhe, situacao === 'aguardando_aprovacao' ? estilos.aguardando : estilos.respondendo]}>{rotulo}</Text>
      ) : null}
    </Pressable>
  );
}

function Separador() {
  return <View style={estilos.separador} />;
}

/** A entrada da lista "Precisa de você", no alto da lista de bots, com quantas coisas esperam a pessoa. */
function EntradaPendencias({ aoAbrir }: { aoAbrir: () => void }) {
  const { linhas, carregando, falhou, truncada, semRota } = usePendencias();
  const incompleta = carregando || falhou || truncada || semRota;
  const quantas = linhas.length;
  const semItens = carregando ? 'Carregando…' : falhou ? 'Falha ao atualizar' : semRota ? 'Só pedidos de aprovação' : truncada ? 'Lista parcial' : 'Nada espera por você';
  const resumo = quantas === 0 ? semItens : quantas === 1 ? '1 item espera por você' : `${quantas} itens esperam por você`;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Precisa de você: ${resumo}${incompleta ? ', a lista pode estar incompleta' : ''}`}
      onPress={aoAbrir}
      style={({ pressed }) => [estilos.entrada, pressed && estilos.linhaPressionada]}>
      <View style={estilos.entradaTexto}>
        <Text style={estilos.nome}>Precisa de você</Text>
        <Text style={estilos.detalhe}>{incompleta && quantas > 0 ? `${resumo} na lista parcial` : resumo}</Text>
      </View>
      {quantas > 0 ? (
        <View style={estilos.contagem}>
          <Text style={estilos.contagemTexto}>{quantas}</Text>
        </View>
      ) : null}
    </Pressable>
  );
}

export default function ListaDeBots() {
  const router = useRouter();
  const margens = useSafeAreaInsets();
  const { sessao } = useSessao();
  const { bots, aprovacoes, erro, atualizando, atualizar } = useListaBots();
  const aprovacoesGoogle = useSelecao((estado) => estado.aprovacoesGoogle);
  const [despareando, definirDespareando] = useState(false);

  const abrir = (id: string): void => router.push({ pathname: '/bots/[id]', params: { id } });
  const servidor = sessao?.servidor ?? '';

  function desparear(): void {
    definirDespareando(true);
    // O servidor é avisado primeiro, por poucos segundos. Com ou sem resposta, a sessão sai do
    // aparelho e o layout raiz leva à tela de pareamento; depois, o aviso push é desligado aqui.
    desparearAparelho(api, guardaSessao, desligarAvisoDoAparelho)
      .catch(() => {
        Alert.alert('Não foi possível apagar o acesso guardado', 'Feche o app, abra de novo e repita o despareamento.');
      })
      .finally(() => definirDespareando(false));
  }

  return (
    <View style={estilos.tela}>
      <Stack.Screen
        options={{
          headerRight: () =>
            despareando ? (
              <ActivityIndicator accessibilityLabel="Despareando" color={cores.primaria} />
            ) : (
              <BotaoCabecalho
                rotulo="Desparear"
                dica="Esquece o servidor neste aparelho e revoga o acesso dele"
                aoTocar={() => confirmarDespareamento(servidor, desparear)}
              />
            ),
        }}
      />
      <EntradaPendencias aoAbrir={() => router.push('/pendencias')} />
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={
          aprovacoesGoogle.length > 0
            ? `Integrações Google, ${aprovacoesGoogle.length} ação externa aguardando aprovação`
            : 'Integrações Google'
        }
        accessibilityHint="Conectar conta Google, definir permissões por bot e aprovar ações externas"
        onPress={() => router.push('/google')}
        style={({ pressed }) => [estilos.entrada, pressed && estilos.linhaPressionada]}>
        <View style={estilos.entradaTexto}>
          <Text style={estilos.nome}>Integrações Google</Text>
          <Text style={estilos.detalhe}>
            {aprovacoesGoogle.length > 0
              ? `${aprovacoesGoogle.length} ação externa aguardando aprovação`
              : 'Gmail, Agenda, Drive, Docs, Slides e Sheets'}
          </Text>
        </View>
        {aprovacoesGoogle.length > 0 ? (
          <View style={estilos.contagem}>
            <Text style={estilos.contagemTexto}>{aprovacoesGoogle.length}</Text>
          </View>
        ) : null}
      </Pressable>
      {erro !== null ? (
        <View style={estilos.aviso}>
          <Aviso texto={erro} />
        </View>
      ) : null}
      {bots === null && erro === null ? (
        <View style={estilos.centro}>
          <ActivityIndicator accessibilityLabel="Carregando os bots" color={cores.primaria} />
        </View>
      ) : (
        <FlatList
          data={bots ?? []}
          keyExtractor={(bot) => bot.id}
          renderItem={({ item }) => <LinhaBot bot={item} situacao={situacaoDoBot(item, aprovacoes)} aoAbrir={abrir} />}
          ItemSeparatorComponent={Separador}
          refreshControl={<RefreshControl refreshing={atualizando} onRefresh={atualizar} tintColor={cores.primaria} />}
          contentContainerStyle={estilos.lista}
          ListEmptyComponent={
            <View style={estilos.vazio}>
              <Text style={estilos.vazioTitulo}>{bots === null ? 'Não deu para carregar os bots' : 'Nenhum bot ainda'}</Text>
              <Text style={estilos.vazioTexto}>
                {bots === null ? 'Puxe a lista para baixo para tentar de novo.' : 'Toque em "Novo bot" para criar o primeiro.'}
              </Text>
            </View>
          }
        />
      )}
      <View style={[estilos.rodape, { paddingBottom: Math.max(margens.bottom, espaco.g) }]}>
        <Botao rotulo="Novo bot" aoTocar={() => router.push('/bots/novo')} desativado={despareando} />
      </View>
    </View>
  );
}

const estilos = StyleSheet.create({
  tela: {
    flex: 1,
    backgroundColor: cores.fundo,
  },
  aviso: {
    paddingHorizontal: espaco.g,
    paddingTop: espaco.m,
  },
  centro: {
    flex: 1,
    alignItems: 'center',
    justifyContent: 'center',
  },
  lista: {
    flexGrow: 1,
    paddingVertical: espaco.p,
  },
  linha: {
    minHeight: 60,
    paddingHorizontal: espaco.g,
    paddingVertical: espaco.m,
    justifyContent: 'center',
    gap: 2,
  },
  linhaPressionada: {
    backgroundColor: cores.fundoSuave,
  },
  nome: {
    fontSize: 17,
    fontWeight: '600',
    color: cores.texto,
  },
  detalhe: {
    fontSize: 14,
    color: cores.textoSuave,
  },
  respondendo: {
    color: cores.primaria,
  },
  aguardando: {
    fontWeight: '700',
    color: cores.perigo,
  },
  entrada: {
    minHeight: 60,
    flexDirection: 'row',
    alignItems: 'center',
    gap: espaco.m,
    paddingHorizontal: espaco.g,
    paddingVertical: espaco.m,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: cores.borda,
  },
  entradaTexto: {
    flex: 1,
    gap: 2,
  },
  contagem: {
    minWidth: 28,
    height: 28,
    paddingHorizontal: espaco.p,
    borderRadius: 14,
    alignItems: 'center',
    justifyContent: 'center',
    backgroundColor: cores.perigo,
  },
  contagemTexto: {
    fontSize: 15,
    fontWeight: '700',
    color: cores.sobrePrimaria,
  },
  separador: {
    height: StyleSheet.hairlineWidth,
    marginLeft: espaco.g,
    backgroundColor: cores.borda,
  },
  vazio: {
    flex: 1,
    alignItems: 'center',
    justifyContent: 'center',
    gap: espaco.p,
    padding: espaco.gg,
  },
  vazioTitulo: {
    fontSize: 17,
    fontWeight: '600',
    color: cores.texto,
  },
  vazioTexto: {
    fontSize: 15,
    textAlign: 'center',
    color: cores.textoSuave,
  },
  rodape: {
    paddingHorizontal: espaco.g,
    paddingTop: espaco.m,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: cores.borda,
    backgroundColor: cores.fundo,
  },
});
