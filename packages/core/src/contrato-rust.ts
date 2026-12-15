// Gera os tipos do contrato em Rust, para o app de desktop, a partir dos esquemas deste pacote.
// Não é exportado pelo `index.ts`: só o teste `contrato-rust.test.ts` o usa, para manter o
// arquivo gerado em dia.
import { z, type ZodType } from 'zod';
import * as core from './index';

type Json = Record<string, unknown>;

/** O que o servidor devolve. A ordem aqui é a ordem no arquivo gerado. */
const RESPOSTAS: Record<string, ZodType> = {
  Saude: core.EsquemaSaude,
  InfoDoServidor: core.EsquemaInfoDoServidor,
  Erro: core.EsquemaErro,
  Dispositivo: core.EsquemaDispositivo,
  RespostaPareamento: core.EsquemaRespostaPareamento,
  ModeloSugerido: core.EsquemaModeloSugerido,
  EsforcoDoMotor: core.EsquemaEsforcoDoMotor,
  MotorDoCatalogo: core.EsquemaMotorDoCatalogo,
  Catalogo: core.EsquemaCatalogo,
  ModoDeAcesso: core.EsquemaModoDeAcesso,
  AcessoDoMotor: core.EsquemaAcessoDoMotor,
  ListaAcessos: core.EsquemaListaAcessos,
  Profissao: core.EsquemaProfissao,
  Biblioteca: core.EsquemaBiblioteca,
  Especialidade: core.EsquemaEspecialidade,
  Bot: core.EsquemaBot,
  ListaBots: core.EsquemaListaBots,
  Template: core.EsquemaTemplate,
  ListaTemplates: core.EsquemaListaTemplates,
  Mensagem: core.EsquemaMensagem,
  ListaMensagens: core.EsquemaListaMensagens,
  RespostaTurno: core.EsquemaRespostaTurno,
  Aprovacao: core.EsquemaAprovacao,
  ListaAprovacoes: core.EsquemaListaAprovacoes,
  Ambiente: core.EsquemaAmbiente,
  ListaAmbientes: core.EsquemaListaAmbientes,
  FluxoDoCanal: core.EsquemaFluxoDoCanal,
  EtapaDoCanal: core.EsquemaEtapaDoCanal,
  PedidoDoCanal: core.EsquemaPedidoDoCanal,
  Canal: core.EsquemaCanal,
  SugestaoDoCanal: core.EsquemaSugestaoDoCanal,
  ColunaDaTarefa: core.EsquemaColunaDaTarefa,
  GastoDaTarefa: core.EsquemaGastoDaTarefa,
  OrigemDoCanal: core.EsquemaOrigemDoCanal,
  Tarefa: core.EsquemaTarefa,
  ListaTarefas: core.EsquemaListaTarefas,
  ListaTarefasArquivadas: core.EsquemaListaTarefasArquivadas,
  PassagemDaTarefa: core.EsquemaPassagemDaTarefa,
  ListaPassagens: core.EsquemaListaPassagens,
  Esteira: core.EsquemaEsteira,
  Pendencia: core.EsquemaPendencia,
  ListaPendencias: core.EsquemaListaPendencias,
  Rotina: core.EsquemaRotina,
  ListaRotinas: core.EsquemaListaRotinas,
  ExecucaoDeRotina: core.EsquemaExecucaoDeRotina,
  ListaExecucoes: core.EsquemaListaExecucoes,
  ServicoGoogle: core.EsquemaServicoGoogle,
  EstadoServicoGoogle: core.EsquemaEstadoServicoGoogle,
  IntegracaoGoogle: core.EsquemaIntegracaoGoogle,
  RespostaInicioOAuthGoogle: core.EsquemaRespostaInicioOAuthGoogle,
  DesconexaoGoogle: core.EsquemaDesconexaoGoogle,
  PermissaoGoogleDoBot: core.EsquemaPermissaoGoogleDoBot,
  PermissoesGoogleDoBot: core.EsquemaPermissoesGoogleDoBot,
  AprovacaoGoogle: core.EsquemaAprovacaoGoogle,
  ListaAprovacoesGoogle: core.EsquemaListaAprovacoesGoogle,
  ResultadoOperacaoGoogle: core.EsquemaResultadoOperacaoGoogle,
  Evento: core.EsquemaEvento,
};

/** O que o cliente manda, como a pessoa digita: antes de o servidor normalizar. */
const PEDIDOS: Record<string, ZodType> = {
  PedidoPareamento: core.EsquemaPedidoPareamento,
  CorDeBot: core.EsquemaCorDeBot,
  PerfilProfissional: core.EsquemaPerfilProfissional,
  Delegacao: core.EsquemaDelegacao,
  TrechoMemoria: core.EsquemaTrechoMemoria,
  BotEntrada: core.EsquemaBotEntrada,
  BotEdicao: core.EsquemaBotEdicao,
  RevisaoDeTemplate: core.EsquemaRevisaoDeTemplate,
  TemplateEntrada: core.EsquemaTemplateEntrada,
  TemplateEdicao: core.EsquemaTemplateEdicao,
  AmbienteEntrada: core.EsquemaAmbienteEntrada,
  AmbienteEdicao: core.EsquemaAmbienteEdicao,
  ConfiguracaoDoCanal: core.EsquemaConfiguracaoDoCanal,
  EnvioAoCanal: core.EsquemaEnvioAoCanal,
  RepasseDoCanal: core.EsquemaRepasseDoCanal,
  NovoFluxoDoCanal: core.EsquemaNovoFluxoDoCanal,
  ParadaDoCanal: core.EsquemaParadaDoCanal,
  ConsultaAoLider: core.EsquemaConsultaAoLider,
  TarefaEntrada: core.EsquemaTarefaEntrada,
  TarefaEdicao: core.EsquemaTarefaEdicao,
  MovimentoDaTarefa: core.EsquemaMovimentoDaTarefa,
  ParadaDaTarefa: core.EsquemaParadaDaTarefa,
  FrequenciaDeRotina: core.EsquemaFrequenciaDeRotina,
  RotinaEntrada: core.EsquemaRotinaEntrada,
  RotinaEdicao: core.EsquemaRotinaEdicao,
  PedidoTurno: core.EsquemaPedidoTurno,
  DecisaoAprovacao: core.EsquemaDecisaoAprovacao,
  AvisoDoDispositivo: core.EsquemaAvisoDoDispositivo,
  ModoDeAcesso: core.EsquemaModoDeAcesso,
  EscolhaDeAcesso: core.EsquemaEscolhaDeAcesso,
  ChaveDoMotor: core.EsquemaChaveDoMotor,
  ServicoGoogle: core.EsquemaServicoGoogle,
  SolicitacaoServicoGoogle: core.EsquemaSolicitacaoServicoGoogle,
  InicioOAuthGoogle: core.EsquemaInicioOAuthGoogle,
  ConclusaoOAuthGoogle: core.EsquemaConclusaoOAuthGoogle,
  AtualizarPermissoesGoogleDoBot: core.EsquemaAtualizarPermissoesGoogleDoBot,
  ParametroGoogle: core.EsquemaParametroGoogle,
  OperacaoGoogle: core.EsquemaOperacaoGoogle,
};

/**
 * Os tipos que levam um segredo. O texto de depuração deles (`{:?}`) diz o tipo e o nome de cada
 * campo, e nunca o valor: um log, um `assert` ou um `dbg!` de quem guarda o tipo não leva o segredo
 * para um arquivo nem para o terminal. Tipo novo com segredo entra aqui.
 */
const SEM_VALOR_NA_DEPURACAO: ReadonlySet<string> = new Set(['ChaveDoMotor', 'PerfilProfissional', 'ConclusaoOAuthGoogle']);

const emSnake = (nome: string): string => nome.replace(/[A-Z]/g, (letra) => `_${letra.toLowerCase()}`);
const emCamel = (nome: string): string => nome.replace(/_([a-z0-9])/g, (_tudo, letra: string) => letra.toUpperCase());
const emPascal = (nome: string): string => {
  const camel = emCamel(nome.toLowerCase() === nome ? nome : emSnake(nome));
  return camel.charAt(0).toUpperCase() + camel.slice(1);
};
const emConstante = (nome: string): string => emSnake(nome).toUpperCase();

function paraJson(esquemas: Record<string, ZodType>, io: 'input' | 'output'): Record<string, Json> {
  const registro = z.registry<{ id: string }>();
  for (const [id, esquema] of Object.entries(esquemas)) registro.add(esquema, { id });
  return z.toJSONSchema(registro, { target: 'draft-7', io }).schemas as Record<string, Json>;
}

function ehObjeto(valor: unknown): valor is Json {
  return typeof valor === 'object' && valor !== null && !Array.isArray(valor);
}

/** Separa `T | null` em `T`. Devolve `null` se o esquema não for dessa forma. */
function semNulo(esquema: Json): Json | null {
  const opcoes = esquema.anyOf;
  if (!Array.isArray(opcoes) || opcoes.length !== 2) return null;
  const naoNulos = opcoes.filter((opcao) => ehObjeto(opcao) && opcao.type !== 'null');
  return naoNulos.length === 1 && ehObjeto(naoNulos[0]) ? naoNulos[0] : null;
}

function valoresDeTexto(esquema: Json): string[] | null {
  if (esquema.type !== 'string') return null;
  if (typeof esquema.const === 'string') return [esquema.const];
  if (Array.isArray(esquema.enum) && esquema.enum.every((valor) => typeof valor === 'string')) return esquema.enum as string[];
  return null;
}

class Gerador {
  private readonly blocos: string[] = [];
  /** Um enum de primeiro nível usado por respostas e por pedidos aparece nas duas listas: sai uma vez só. */
  private readonly enumsDeclarados = new Set<string>();
  /** Os tipos com segredo que já saíram com o texto de depuração sem valor. */
  private readonly semValorNaDepuracao = new Set<string>();
  /** As estruturas que são o valor padrão de um campo: saem com `Default`, que é de onde o campo ausente tira o valor. */
  private readonly comPadrao = new Set<string>();

  private enumDeTexto(nome: string, valores: string[]): void {
    const linhas = valores.map((valor) => `    #[serde(rename = "${valor}")]\n    ${emPascal(valor)},`);
    this.blocos.push(
      `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]\npub enum ${nome} {\n${linhas.join('\n')}\n}`,
    );
  }

  /** O tipo Rust de um campo. Enums de texto ganham um tipo próprio, com o nome do dono e do campo. */
  private tipo(esquema: Json, dono: string, campo: string): string {
    if (typeof esquema.$ref === 'string') return esquema.$ref;
    // Um tipo com nome, usado num campo opcional, vem embrulhado numa lista de um só.
    if (Array.isArray(esquema.allOf) && esquema.allOf.length === 1 && ehObjeto(esquema.allOf[0])) {
      return this.tipo(esquema.allOf[0], dono, campo);
    }
    const interno = semNulo(esquema);
    if (interno) return `Option<${this.tipo(interno, dono, campo)}>`;

    const valores = valoresDeTexto(esquema);
    if (valores) {
      const nome = `${dono}${emPascal(campo)}`;
      this.enumDeTexto(nome, valores);
      return nome;
    }
    switch (esquema.type) {
      case 'string':
        return 'String';
      case 'boolean':
        return 'bool';
      case 'integer':
        return [esquema.minimum, esquema.exclusiveMinimum].some((piso) => typeof piso === 'number' && piso >= 0) ? 'u64' : 'i64';
      case 'number':
        return 'f64';
      case 'array':
        if (ehObjeto(esquema.items)) return `Vec<${this.tipo(esquema.items, dono, campo)}>`;
        break;
      default:
        break;
    }
    throw new Error(`contrato-rust: não sei representar ${dono}.${campo}: ${JSON.stringify(esquema)}`);
  }

  /** As linhas dos campos de um objeto, na ordem do esquema. `ignorar` é o campo que marca a variante. */
  private campos(esquema: Json, dono: string, recuo: string, publico: boolean, ignorar?: string): string[] {
    const propriedades = ehObjeto(esquema.properties) ? esquema.properties : {};
    const obrigatorios = new Set(Array.isArray(esquema.required) ? (esquema.required as string[]) : []);
    const linhas: string[] = [];
    for (const [nome, bruto] of Object.entries(propriedades)) {
      if (nome === ignorar || !ehObjeto(bruto)) continue;
      let tipo = this.tipo(bruto, dono, nome);
      const atributos: string[] = [];
      if (obrigatorios.has(nome) && 'default' in bruto) {
        // Campo de resposta com valor padrão: um servidor anterior a ele não o manda, e o
        // cliente fica com o mesmo valor que o esquema dá.
        if (bruto.default === null && tipo.startsWith('Option<')) {
          atributos.push('default');
        } else if (typeof bruto.default === 'string' && tipo === 'String') {
          const funcao = `padrao${emSnake(dono)}_${emSnake(nome)}`;
          this.blocos.push(`fn ${funcao}() -> String {\n    ${JSON.stringify(bruto.default)}.to_owned()\n}`);
          atributos.push(`default = "${funcao}"`);
        } else if (ehObjeto(bruto.default) && this.comPadrao.has(tipo)) {
          // O padrão é um objeto inteiro: o cliente usa o `Default` da estrutura, que só dá zero,
          // vazio, falso e nulo. Um padrão com outro valor não sairia igual dos dois lados.
          if (!Object.values(bruto.default).every((valor) => valor === 0 || valor === null || valor === '' || valor === false)) {
            throw new Error(`contrato-rust: o padrão de ${dono}.${nome} não é o que a estrutura dá sozinha: ${JSON.stringify(bruto.default)}`);
          }
          atributos.push('default');
        } else {
          throw new Error(`contrato-rust: não sei o valor padrão de ${dono}.${nome}: ${JSON.stringify(bruto.default)}`);
        }
      } else if (!obrigatorios.has(nome)) {
        if (tipo.startsWith('Option<') && !('default' in bruto)) {
          // Ausente e nulo dizem coisas diferentes: "não mexer" e "apagar o valor".
          tipo = `Option<${tipo}>`;
          atributos.push('default', 'skip_serializing_if = "Option::is_none"', 'with = "crate::opcional_nulo"');
        } else {
          if (!tipo.startsWith('Option<')) tipo = `Option<${tipo}>`;
          atributos.push('default', 'skip_serializing_if = "Option::is_none"');
        }
      }
      const emRust = emSnake(nome);
      if (emCamel(emRust) !== nome) atributos.unshift(`rename = "${nome}"`);
      if (atributos.length > 0) linhas.push(`${recuo}#[serde(${atributos.join(', ')})]`);
      linhas.push(`${recuo}${publico ? 'pub ' : ''}${emRust}: ${tipo},`);
    }
    return linhas;
  }

  private estrutura(nome: string, esquema: Json): void {
    const campos = this.campos(esquema, nome, '    ', true);
    const comSegredo = SEM_VALOR_NA_DEPURACAO.has(nome);
    const base = comSegredo ? 'Clone, PartialEq, Serialize, Deserialize' : 'Debug, Clone, PartialEq, Serialize, Deserialize';
    const derivados = this.comPadrao.has(nome) ? base.replace('Clone,', 'Clone, Default,') : base;
    this.blocos.push(`#[derive(${derivados})]\n#[serde(rename_all = "camelCase")]\npub struct ${nome} {\n${campos.join('\n')}\n}`);
    if (!comSegredo) return;
    this.semValorNaDepuracao.add(nome);
    const nomes = Object.keys(ehObjeto(esquema.properties) ? esquema.properties : {}).map(emSnake);
    const ocultos = nomes.map((campo) => `.field("${campo}", &format_args!("<oculto>"))`).join('');
    this.blocos.push(
      [
        '/// Leva um segredo: o texto de depuração diz os campos e nunca o valor deles.',
        `impl std::fmt::Debug for ${nome} {`,
        "    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {",
        `        f.debug_struct("${nome}")${ocultos}.finish()`,
        '    }',
        '}',
      ].join('\n'),
    );
  }

  /** Falha se um tipo da lista de segredos não saiu como estrutura: sairia com o `Debug` derivado, ou nem sairia. */
  exigirSegredosOcultos(): void {
    for (const nome of SEM_VALOR_NA_DEPURACAO) {
      if (!this.semValorNaDepuracao.has(nome)) throw new Error(`contrato-rust: ${nome} leva um segredo e não saiu como estrutura`);
    }
  }

  /** Uma união marcada por um campo de texto fixo vira um enum com esse campo como marca. */
  private uniao(nome: string, variantes: Json[]): void {
    const primeira = variantes[0];
    const marca = Object.entries(ehObjeto(primeira?.properties) ? primeira.properties : {}).find(
      ([, campo]) => ehObjeto(campo) && typeof campo.const === 'string',
    )?.[0];
    if (!marca) throw new Error(`contrato-rust: união ${nome} sem campo que marque a variante`);

    const linhas: string[] = [];
    for (const variante of variantes) {
      const propriedades = ehObjeto(variante.properties) ? variante.properties : {};
      const valor = ehObjeto(propriedades[marca]) ? propriedades[marca].const : undefined;
      if (typeof valor !== 'string') throw new Error(`contrato-rust: variante de ${nome} sem "${marca}" fixo`);
      const nomeDaVariante = emPascal(valor);
      const campos = this.campos(variante, `${nome}${nomeDaVariante}`, '        ', false, marca);
      linhas.push(
        campos.length === 0
          ? `    #[serde(rename = "${valor}")]\n    ${nomeDaVariante},`
          : `    #[serde(rename = "${valor}", rename_all = "camelCase")]\n    ${nomeDaVariante} {\n${campos.join('\n')}\n    },`,
      );
    }
    this.blocos.push(
      `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n#[serde(tag = "${marca}")]\npub enum ${nome} {\n${linhas.join('\n')}\n}`,
    );
  }

  /** Anota as estruturas que um campo de `esquema` usa como valor padrão, antes de qualquer uma sair. */
  private anotarPadroes(esquema: Json): void {
    for (const bruto of Object.values(ehObjeto(esquema.properties) ? esquema.properties : {})) {
      if (!ehObjeto(bruto) || !ehObjeto(bruto.default)) continue;
      const interno = Array.isArray(bruto.allOf) && bruto.allOf.length === 1 && ehObjeto(bruto.allOf[0]) ? bruto.allOf[0] : bruto;
      if (typeof interno.$ref === 'string') this.comPadrao.add(interno.$ref);
    }
  }

  declarar(esquemas: Record<string, Json>): void {
    for (const esquema of Object.values(esquemas)) this.anotarPadroes(esquema);
    for (const [nome, esquema] of Object.entries(esquemas)) {
      const valores = valoresDeTexto(esquema);
      if (valores) {
        if (!this.enumsDeclarados.has(nome)) this.enumDeTexto(nome, valores);
        this.enumsDeclarados.add(nome);
      } else if (Array.isArray(esquema.oneOf)) this.uniao(nome, esquema.oneOf.filter(ehObjeto));
      else if (esquema.type === 'object') this.estrutura(nome, esquema);
      else throw new Error(`contrato-rust: ${nome} não é objeto, união nem enum de texto`);
    }
  }

  texto(): string {
    return this.blocos.join('\n\n');
  }
}

/** O conteúdo de `apps/desktop/crates/cliente/src/contrato.rs`. */
export function gerarContratoRust(): string {
  const limites = Object.entries(core.LIMITES).map(([nome, valor]) => `    pub const ${emConstante(nome)}: usize = ${valor};`);
  const gerador = new Gerador();
  gerador.declarar(paraJson(RESPOSTAS, 'output'));
  gerador.declarar(paraJson(PEDIDOS, 'input'));
  gerador.exigirSegredosOcultos();

  return `// Gerado de packages/core/src/index.ts. Não editar à mão.
// Para atualizar: pnpm --filter @awikabot/core contrato
// O teste do core falha enquanto este arquivo estiver diferente do que o contrato diz.

use serde::{Deserialize, Serialize};

/// Versão do contrato entre servidor e clientes.
pub const VERSAO_PROTOCOLO: u64 = ${core.VERSAO_PROTOCOLO};
/// Intervalo do sinal de vida do fluxo de eventos, em milissegundos.
pub const INTERVALO_PING_MS: u64 = ${core.INTERVALO_PING_MS};
/// Quanto um pedido de aprovação espera pela pessoa, em milissegundos.
pub const ESPERA_APROVACAO_MS: u64 = ${core.ESPERA_APROVACAO_MS};
/// O motor do bot que não diz o seu.
pub const MOTOR_PADRAO: &str = ${JSON.stringify(core.MOTOR_PADRAO)};

/// Limites que o servidor aplica. O cliente usa os mesmos nos campos.
pub mod limites {
${limites.join('\n')}
}

${gerador.texto()}
`;
}
