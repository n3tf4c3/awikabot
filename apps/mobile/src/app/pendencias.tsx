import { useRouter } from 'expo-router';
import { ActivityIndicator, FlatList, Pressable, RefreshControl, StyleSheet, Text, View } from 'react-native';

import { Aviso } from '@/components/Aviso';
import { usePendencias } from '@/hooks/use-pendencias';
import type { LinhaDePendencia } from '@/lib/pendencias';
import { cores, espaco } from '@/tema';

function Linha({ linha, aoAbrir }: { linha: LinhaDePendencia; aoAbrir: (botId: string) => void }) {
  const conteudo = (
    <>
      <Text style={[estilos.titulo, linha.tipo === 'aprovacao' && estilos.tituloDoPedido]} numberOfLines={2}>
        {linha.titulo}
      </Text>
      <Text style={estilos.detalhe}>{linha.detalhe}</Text>
    </>
  );
  const botId = linha.botDaConversa;
  // O celular não tem quadro: a tarefa e a fila aparecem, mas o toque não leva a lugar nenhum.
  if (botId === null) {
    return (
      <View accessible accessibilityLabel={`${linha.titulo}. ${linha.detalhe}`} style={estilos.linha}>
        {conteudo}
      </View>
    );
  }
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={linha.titulo}
      accessibilityHint="Abre a conversa do bot, onde está o cartão do pedido"
      onPress={() => aoAbrir(botId)}
      style={({ pressed }) => [estilos.linha, pressed && estilos.linhaPressionada]}>
      {conteudo}
    </Pressable>
  );
}

function Separador() {
  return <View style={estilos.separador} />;
}

/**
 * "Precisa de você": tudo o que só anda quando a pessoa age, em todos os bots. A lista não decide
 * nada: o toque num pedido leva ao cartão, na conversa do bot, e só os botões dele aprovam ou negam.
 */
export default function Pendencias() {
  const router = useRouter();
  const { linhas, carregando, falhou, truncada, semRota, atualizando, atualizar } = usePendencias();
  const abrir = (botId: string): void => router.push({ pathname: '/bots/[id]', params: { id: botId } });

  return (
    <View style={estilos.tela}>
      {falhou || truncada || semRota ? (
        <View style={estilos.avisos}>
          {falhou ? <Aviso texto="Não foi possível atualizar tudo. O app tentará de novo automaticamente." /> : null}
          {truncada ? <Aviso tipo="informacao" texto="Há mais pendências do que o servidor consegue mostrar nesta lista." /> : null}
          {semRota ? (
            <Aviso tipo="informacao" texto="Este servidor não informa as tarefas que esperam você: aparecem só os pedidos de aprovação." />
          ) : null}
        </View>
      ) : null}
      {carregando && linhas.length === 0 ? (
        <View style={estilos.centro}>
          <ActivityIndicator accessibilityLabel="Carregando o que espera por você" color={cores.primaria} />
        </View>
      ) : (
        <FlatList
          data={linhas}
          keyExtractor={(linha) => linha.chave}
          renderItem={({ item }) => <Linha linha={item} aoAbrir={abrir} />}
          ItemSeparatorComponent={Separador}
          refreshControl={<RefreshControl refreshing={atualizando} onRefresh={atualizar} tintColor={cores.primaria} />}
          contentContainerStyle={estilos.lista}
          ListEmptyComponent={falhou || truncada || semRota ? undefined : (
            <View style={estilos.vazio}>
              <Text style={estilos.vazioTitulo}>Nada espera por você.</Text>
              <Text style={estilos.vazioTexto}>Um pedido de aprovação aparece aqui assim que chega.</Text>
            </View>
          )}
        />
      )}
    </View>
  );
}

const estilos = StyleSheet.create({
  tela: {
    flex: 1,
    backgroundColor: cores.fundo,
  },
  avisos: {
    paddingHorizontal: espaco.g,
    paddingTop: espaco.m,
    gap: espaco.p,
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
  titulo: {
    fontSize: 17,
    fontWeight: '600',
    color: cores.texto,
  },
  tituloDoPedido: {
    color: cores.perigo,
  },
  detalhe: {
    fontSize: 14,
    color: cores.textoSuave,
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
});
