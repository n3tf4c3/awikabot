import { useCallback, useEffect, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Linking,
  Pressable,
  RefreshControl,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from 'react-native';
import type {
  IntegracaoGoogle,
  PermissaoGoogleDoBot,
  RespostaInicioOAuthGoogle,
  SolicitacaoServicoGoogle,
} from '@awikabot/core';

import { Aviso } from '@/components/Aviso';
import { Botao } from '@/components/Botao';
import { Campo } from '@/components/Campo';
import { useListaBots } from '@/hooks/use-lista-bots';
import {
  REDIRECT_PADRAO_OAUTH_GOOGLE,
  SERVIDOR_SEM_GOOGLE,
  alternarSelecaoServico,
  descreverErroGoogle,
  ehServidorSemGoogle,
  escoposPrevistos,
  nomeCurtoDoServicoGoogle,
  nomeDoServicoGoogle,
  normalizarPermissoesDoBot,
  permissoesVaziasDoBot,
  rotuloDoServicoNaConta,
  selecaoInicialOAuth,
} from '@/lib/google';
import { useDados, useSelecao } from '@/provedores/dados';
import { api } from '@/servicos';
import { cores, espaco } from '@/tema';

function ChipAlternar({
  rotulo,
  ativo,
  aoTocar,
}: {
  rotulo: string;
  ativo: boolean;
  aoTocar: () => void;
}) {
  return (
    <Pressable
      accessibilityRole="switch"
      accessibilityState={{ checked: ativo }}
      accessibilityLabel={rotulo}
      onPress={aoTocar}
      style={({ pressed }) => [
        estilos.chip,
        ativo && estilos.chipAtivo,
        pressed && estilos.pressionado,
      ]}>
      <Text style={[estilos.chipTexto, ativo && estilos.chipTextoAtivo]}>{rotulo}</Text>
    </Pressable>
  );
}

/**
 * Tela "Integrações Google" no celular:
 * - mostra o estado da conta e de cada um dos 6 serviços;
 * - exibe a prévia exata dos escopos antes de abrir o consentimento OAuth;
 * - permite configurar leitura/escrita por serviço e por bot (todos nascem desligados);
 * - lista ações externas pendentes para aprovar ou negar;
 * - oferece desconexão imediata.
 */
export default function IntegracoesGoogle() {
  const { bots, atualizar: atualizarBots } = useListaBots();
  const { armazem } = useDados();
  const aprovacoes = useSelecao((estado) => estado.aprovacoesGoogle);
  const [carregando, definirCarregando] = useState(true);
  const [atualizando, definirAtualizando] = useState(false);
  const [servidorAnterior, definirServidorAnterior] = useState(false);
  const [erro, definirErro] = useState<string | null>(null);
  const [mensagem, definirMensagem] = useState<string | null>(null);
  const [integracao, definirIntegracao] = useState<IntegracaoGoogle | null>(null);
  const [selecaoOAuth, definirSelecaoOAuth] = useState<SolicitacaoServicoGoogle[]>([]);
  const [oauthPendente, definirOAuthPendente] = useState<RespostaInicioOAuthGoogle | null>(null);
  const [codigoOAuth, definirCodigoOAuth] = useState('');
  const [ocupado, definirOcupado] = useState(false);

  const [botIdSelecionado, definirBotIdSelecionado] = useState<string | null>(null);
  const [permissoesBot, definirPermissoesBot] = useState<PermissaoGoogleDoBot[]>(permissoesVaziasDoBot());
  const [carregandoPermissoes, definirCarregandoPermissoes] = useState(false);
  const [salvandoPermissoes, definirSalvandoPermissoes] = useState(false);

  const botIdAtivo =
    botIdSelecionado !== null && bots?.some((b) => b.id === botIdSelecionado) ? botIdSelecionado : (bots?.[0]?.id ?? null);

  const recarregar = useCallback(async () => {
    definirAtualizando(true);
    definirErro(null);
    try {
      const estado = await api.integracaoGoogle();
      definirServidorAnterior(false);
      definirIntegracao(estado);
      definirSelecaoOAuth(selecaoInicialOAuth(estado));
      try {
        const lista = await api.listarAprovacoesGoogle();
        armazem.despachar({ tipo: 'aprovacoes_google_carregadas', aprovacoes: lista.aprovacoes });
      } catch {
        // Mantém o estado atual do armazém em caso de falha transitória.
      }
    } catch (e) {
      if (ehServidorSemGoogle(e)) {
        definirServidorAnterior(true);
        definirIntegracao(null);
      } else {
        definirErro(descreverErroGoogle(e));
      }
    } finally {
      definirAtualizando(false);
    }
  }, [armazem]);

  useEffect(() => {
    let cancelado = false;
    void (async () => {
      try {
        const estado = await api.integracaoGoogle();
        if (cancelado) return;
        definirServidorAnterior(false);
        definirIntegracao(estado);
        definirSelecaoOAuth(selecaoInicialOAuth(estado));
        try {
          const lista = await api.listarAprovacoesGoogle();
          if (!cancelado) armazem.despachar({ tipo: 'aprovacoes_google_carregadas', aprovacoes: lista.aprovacoes });
        } catch {
          // Mantém o estado atual do armazém.
        }
      } catch (e) {
        if (cancelado) return;
        if (ehServidorSemGoogle(e)) {
          definirServidorAnterior(true);
          definirIntegracao(null);
        } else {
          definirErro(descreverErroGoogle(e));
        }
      } finally {
        if (!cancelado) definirCarregando(false);
      }
    })();
    return () => {
      cancelado = true;
    };
  }, [armazem]);

  useEffect(() => {
    if (!integracao || botIdAtivo === null) return;
    let cancelado = false;
    void (async () => {
      try {
        const resp = await api.permissoesGoogleDoBot(botIdAtivo);
        if (!cancelado) {
          definirPermissoesBot(normalizarPermissoesDoBot(resp.permissoes));
          definirCarregandoPermissoes(false);
        }
      } catch (e) {
        if (!cancelado) {
          definirErro(descreverErroGoogle(e));
          definirCarregandoPermissoes(false);
        }
      }
    })();
    return () => {
      cancelado = true;
    };
  }, [integracao, botIdAtivo]);

  async function iniciarOAuth(): Promise<void> {
    const escolhidos = selecaoOAuth.filter((s) => s.leitura || s.escrita);
    if (escolhidos.length === 0) {
      definirErro('Selecione ao menos um serviço (leitura ou escrita) antes de iniciar o OAuth.');
      return;
    }
    definirOcupado(true);
    definirErro(null);
    definirMensagem(null);
    try {
      const resposta = await api.iniciarOAuthGoogle({
        servicos: escolhidos,
        redirectUri: REDIRECT_PADRAO_OAUTH_GOOGLE,
      });
      definirOAuthPendente(resposta);
      definirCodigoOAuth('');
      definirMensagem('Autorização preparada. Abra o consentimento no navegador e cole o código devolvido.');
    } catch (e) {
      definirErro(descreverErroGoogle(e));
    } finally {
      definirOcupado(false);
    }
  }

  async function concluirOAuth(): Promise<void> {
    if (!oauthPendente) return;
    const limpo = codigoOAuth.trim();
    if (!limpo) {
      definirErro('Cole o código devolvido pelo Google para concluir a conexão.');
      return;
    }
    definirOcupado(true);
    definirErro(null);
    definirMensagem(null);
    try {
      const atualizada = await api.concluirOAuthGoogle({ codigo: limpo, estado: oauthPendente.estado });
      definirIntegracao(atualizada);
      definirSelecaoOAuth(selecaoInicialOAuth(atualizada));
      definirOAuthPendente(null);
      definirCodigoOAuth('');
      definirMensagem(`Conta Google conectada (${atualizada.servicosConectados} de ${atualizada.servicos.length} serviços ativos).`);
    } catch (e) {
      definirErro(descreverErroGoogle(e));
    } finally {
      definirOcupado(false);
    }
  }

  function confirmarDesconexao(): void {
    Alert.alert(
      'Desconectar conta Google?',
      'Os tokens serão apagados imediatamente no servidor e todas as aprovações externas pendentes serão canceladas.',
      [
        { text: 'Cancelar', style: 'cancel' },
        {
          text: 'Desconectar',
          style: 'destructive',
          onPress: () => {
            void (async () => {
              definirOcupado(true);
              definirErro(null);
              definirMensagem(null);
              try {
                const desc = await api.desconectarGoogle();
                definirOAuthPendente(null);
                definirCodigoOAuth('');
                armazem.despachar({ tipo: 'aprovacoes_google_carregadas', aprovacoes: [] });
                definirMensagem(
                  desc.revogacaoRemota
                    ? 'Conta Google desconectada e acesso revogado no Google.'
                    : 'Conta desconectada localmente. A revogação remota falhou; confira também na conta Google.',
                );
                await recarregar();
              } catch (e) {
                definirErro(descreverErroGoogle(e));
              } finally {
                definirOcupado(false);
              }
            })();
          },
        },
      ],
    );
  }

  async function salvarPermissoes(): Promise<void> {
    if (!botIdAtivo) return;
    definirSalvandoPermissoes(true);
    definirErro(null);
    definirMensagem(null);
    try {
      const salvo = await api.atualizarPermissoesGoogleDoBot(botIdAtivo, { permissoes: permissoesBot });
      definirPermissoesBot(normalizarPermissoesDoBot(salvo.permissoes));
      definirMensagem('Permissões Google do bot salvas.');
      atualizarBots();
    } catch (e) {
      definirErro(descreverErroGoogle(e));
    } finally {
      definirSalvandoPermissoes(false);
    }
  }

  async function decidir(id: string, decisao: 'aprovar' | 'negar'): Promise<void> {
    definirOcupado(true);
    definirErro(null);
    definirMensagem(null);
    try {
      const resolvida = await api.decidirAprovacaoGoogle(id, { decisao });
      armazem.despachar({ tipo: 'evento', evento: { tipo: 'google_aprovacao_resolvida', aprovacao: resolvida } });
      definirMensagem(decisao === 'aprovar' ? 'Ação externa Google aprovada.' : 'Ação externa Google negada.');
    } catch (e) {
      definirErro(descreverErroGoogle(e));
    } finally {
      definirOcupado(false);
    }
  }

  if (carregando) {
    return (
      <View style={estilos.centro}>
        <ActivityIndicator accessibilityLabel="Carregando integrações Google" color={cores.primaria} />
      </View>
    );
  }

  if (servidorAnterior) {
    return (
      <View style={estilos.tela}>
        <View style={estilos.secao}>
          <Aviso tipo="informacao" texto={SERVIDOR_SEM_GOOGLE} />
        </View>
      </View>
    );
  }

  const previstos = integracao ? escoposPrevistos(integracao, selecaoOAuth) : [];

  return (
    <ScrollView
      style={estilos.tela}
      contentContainerStyle={estilos.conteudo}
      refreshControl={<RefreshControl refreshing={atualizando} onRefresh={() => void recarregar()} tintColor={cores.primaria} />}>
      <Text style={estilos.intro}>
        Conecte uma conta Google uma vez e escolha leitura e escrita separadamente por serviço e por bot. Tokens ficam só no servidor (fora do banco e dos backups), e ações externas sempre exigem aprovação.
      </Text>

      {erro !== null ? <Aviso texto={erro} /> : null}
      {mensagem !== null ? <Aviso tipo="informacao" texto={mensagem} /> : null}

      {integracao !== null ? (
        <>
          {/* 1. Aprovações externas pendentes (no topo para decidir sem rolar) */}
          {aprovacoes.length > 0 ? (
            <View style={[estilos.cartao, estilos.cartaoAprovacao]}>
              <Text style={[estilos.tituloCartao, estilos.tituloPerigo]}>Ações externas Google aguardando aprovação</Text>
              {aprovacoes.map((aprov) => {
                const nomeBot = bots?.find((b) => b.id === aprov.botId)?.nome ?? 'Bot';
                return (
                  <View key={aprov.id} style={estilos.itemAprovacao}>
                    <Text style={estilos.nomeServico}>
                      {nomeBot} · {nomeCurtoDoServicoGoogle(aprov.servico)} · {aprov.operacao}
                    </Text>
                    <Text style={estilos.detalhe}>Destino: {aprov.destino}</Text>
                    <Text style={estilos.textoComum}>{aprov.resumo}</Text>
                    <View style={estilos.botoesLinha}>
                      <Botao
                        rotulo="Aprovar"
                        ocupado={ocupado}
                        aoTocar={() => void decidir(aprov.id, 'aprovar')}
                        style={estilos.botaoFlex}
                      />
                      <Botao
                        rotulo="Negar"
                        variante="secundaria"
                        ocupado={ocupado}
                        aoTocar={() => void decidir(aprov.id, 'negar')}
                        style={estilos.botaoFlex}
                      />
                    </View>
                  </View>
                );
              })}
            </View>
          ) : null}

          {/* 2. Estado da conta e dos 6 serviços */}
          <View style={estilos.cartao}>
            <Text style={estilos.tituloCartao}>
              {integracao.conectada
                ? integracao.contaRotulo
                  ? `Conta conectada (${integracao.contaRotulo})`
                  : 'Conta Google conectada'
                : 'Nenhuma conta Google conectada'}
            </Text>
            <Text style={estilos.detalhe}>
              {integracao.servicosConectados} de {integracao.servicos.length} serviços conectados
            </Text>
            {!integracao.oauthConfigurado ? (
              <Aviso tipo="informacao" texto="Configure AWIKA_GOOGLE_CLIENT_ID no servidor para habilitar o fluxo OAuth." />
            ) : null}
            {integracao.servicos.map((servico) => (
              <View key={servico.servico} style={estilos.linhaServico}>
                <Text style={estilos.nomeServico}>{servico.nome}</Text>
                <Text style={estilos.detalhe}>{rotuloDoServicoNaConta(servico)}</Text>
              </View>
            ))}
            {integracao.conectada ? (
              <Botao
                rotulo="Desconectar conta Google"
                variante="perigo"
                ocupado={ocupado}
                aoTocar={confirmarDesconexao}
              />
            ) : null}
          </View>

          {/* 3. Consentimento OAuth com prévia */}
          <View style={estilos.cartao}>
            <Text style={estilos.tituloCartao}>Conectar ou atualizar consentimento OAuth</Text>
            <Text style={estilos.detalhe}>
              Escolha abaixo o que será solicitado ao Google antes de abrir a tela de consentimento:
            </Text>
            {selecaoOAuth.map((item) => (
              <View key={item.servico} style={estilos.linhaServico}>
                <Text style={estilos.nomeServico}>{nomeDoServicoGoogle(item.servico)}</Text>
                <View style={estilos.grupoChips}>
                  <ChipAlternar
                    rotulo="Leitura"
                    ativo={item.leitura}
                    aoTocar={() => definirSelecaoOAuth((atual) => alternarSelecaoServico(atual, item.servico, 'leitura'))}
                  />
                  <ChipAlternar
                    rotulo="Escrita"
                    ativo={item.escrita}
                    aoTocar={() => definirSelecaoOAuth((atual) => alternarSelecaoServico(atual, item.servico, 'escrita'))}
                  />
                </View>
              </View>
            ))}
            {previstos.length > 0 ? (
              <View style={estilos.previa}>
                <Text style={estilos.subtitulo}>Será solicitado no consentimento</Text>
                {previstos.map((p) => (
                  <View key={`${p.servico}-${p.escopo}`} style={estilos.itemPrevia}>
                    <Text style={estilos.textoComum}>{p.rotulo}</Text>
                    <Text style={estilos.escopo}>{p.escopo}</Text>
                  </View>
                ))}
              </View>
            ) : null}
            <Botao rotulo="Preparar autorização Google" ocupado={ocupado} aoTocar={() => void iniciarOAuth()} />
            {oauthPendente !== null ? (
              <View style={estilos.previa}>
                <Text style={estilos.subtitulo}>Concluir autorização</Text>
                <Botao
                  rotulo="Abrir consentimento no navegador"
                  variante="secundaria"
                  aoTocar={() => void Linking.openURL(oauthPendente.urlAutorizacao)}
                />
                <Campo
                  rotulo="Código devolvido pelo Google"
                  valor={codigoOAuth}
                  aoMudar={definirCodigoOAuth}
                  secureTextEntry
                  autoCapitalize="none"
                  autoCorrect={false}
                  placeholder="Cole o código de autorização"
                />
                <View style={estilos.botoesLinha}>
                  <Botao
                    rotulo="Concluir conexão"
                    ocupado={ocupado}
                    aoTocar={() => void concluirOAuth()}
                    style={estilos.botaoFlex}
                  />
                  <Botao
                    rotulo="Cancelar"
                    variante="secundaria"
                    aoTocar={() => {
                      definirOAuthPendente(null);
                      definirCodigoOAuth('');
                    }}
                    style={estilos.botaoFlex}
                  />
                </View>
              </View>
            ) : null}
          </View>

          {/* 4. Permissões separadas por bot */}
          <View style={estilos.cartao}>
            <Text style={estilos.tituloCartao}>Permissões por bot</Text>
            <Text style={estilos.detalhe}>
              Todo bot começa com acessos desligados. A delegação nunca transfere permissões de um bot para outro.
            </Text>
            {!bots || bots.length === 0 ? (
              <Text style={estilos.detalhe}>Crie um bot para configurar acessos Google.</Text>
            ) : (
              <>
                <View style={estilos.listaBots}>
                  {bots.map((bot) => (
                    <ChipAlternar
                      key={bot.id}
                      rotulo={bot.nome}
                      ativo={bot.id === botIdAtivo}
                      aoTocar={() => {
                        definirCarregandoPermissoes(true);
                        definirBotIdSelecionado(bot.id);
                      }}
                    />
                  ))}
                </View>
                {carregandoPermissoes ? (
                  <ActivityIndicator color={cores.primaria} />
                ) : (
                  <>
                    {permissoesBot.map((perm) => (
                      <View key={perm.servico} style={estilos.linhaServico}>
                        <Text style={estilos.nomeServico}>{nomeDoServicoGoogle(perm.servico)}</Text>
                        <View style={estilos.grupoChips}>
                          <ChipAlternar
                            rotulo="Leitura"
                            ativo={perm.leitura}
                            aoTocar={() =>
                              definirPermissoesBot((atual) => alternarSelecaoServico(atual, perm.servico, 'leitura'))
                            }
                          />
                          <ChipAlternar
                            rotulo="Escrita"
                            ativo={perm.escrita}
                            aoTocar={() =>
                              definirPermissoesBot((atual) => alternarSelecaoServico(atual, perm.servico, 'escrita'))
                            }
                          />
                        </View>
                      </View>
                    ))}
                    <Botao
                      rotulo="Salvar permissões do bot"
                      ocupado={salvandoPermissoes}
                      aoTocar={() => void salvarPermissoes()}
                    />
                  </>
                )}
              </>
            )}
          </View>
        </>
      ) : null}
    </ScrollView>
  );
}

const estilos = StyleSheet.create({
  tela: {
    flex: 1,
    backgroundColor: cores.fundo,
  },
  centro: {
    flex: 1,
    alignItems: 'center',
    justifyContent: 'center',
    backgroundColor: cores.fundo,
  },
  secao: {
    padding: espaco.g,
  },
  conteudo: {
    padding: espaco.g,
    gap: espaco.g,
    paddingBottom: espaco.gg,
  },
  intro: {
    fontSize: 14,
    color: cores.textoSuave,
    lineHeight: 20,
  },
  cartao: {
    padding: espaco.g,
    borderRadius: 12,
    borderWidth: 1,
    borderColor: cores.borda,
    backgroundColor: cores.fundo,
    gap: espaco.m,
  },
  cartaoAprovacao: {
    borderColor: cores.perigo,
    backgroundColor: cores.fundoPerigo,
  },
  tituloCartao: {
    fontSize: 17,
    fontWeight: '700',
    color: cores.texto,
  },
  tituloPerigo: {
    color: cores.perigo,
  },
  subtitulo: {
    fontSize: 14,
    fontWeight: '600',
    color: cores.texto,
  },
  detalhe: {
    fontSize: 14,
    color: cores.textoSuave,
  },
  textoComum: {
    fontSize: 15,
    color: cores.texto,
  },
  linhaServico: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: espaco.p,
  },
  nomeServico: {
    fontSize: 15,
    fontWeight: '600',
    color: cores.texto,
    flexShrink: 1,
  },
  grupoChips: {
    flexDirection: 'row',
    gap: espaco.p,
  },
  listaBots: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    gap: espaco.p,
  },
  chip: {
    paddingHorizontal: espaco.m,
    paddingVertical: 6,
    borderRadius: 8,
    borderWidth: 1,
    borderColor: cores.borda,
    backgroundColor: cores.fundoSuave,
  },
  chipAtivo: {
    borderColor: cores.primaria,
    backgroundColor: cores.primaria,
  },
  chipTexto: {
    fontSize: 14,
    fontWeight: '600',
    color: cores.texto,
  },
  chipTextoAtivo: {
    color: cores.sobrePrimaria,
  },
  pressionado: {
    opacity: 0.75,
  },
  previa: {
    padding: espaco.m,
    borderRadius: 10,
    backgroundColor: cores.fundoSuave,
    gap: espaco.p,
  },
  itemPrevia: {
    gap: 2,
  },
  escopo: {
    fontSize: 12,
    color: cores.textoSuave,
  },
  itemAprovacao: {
    padding: espaco.m,
    borderRadius: 10,
    backgroundColor: cores.fundo,
    borderWidth: 1,
    borderColor: cores.borda,
    gap: espaco.p,
  },
  botoesLinha: {
    flexDirection: 'row',
    gap: espaco.p,
  },
  botaoFlex: {
    flex: 1,
  },
});
