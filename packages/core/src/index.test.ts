import { describe, expect, it } from 'vitest';
import {
  CORES_DE_BOT,
  EsquemaAprovacao,
  EsquemaDecisaoAprovacao,
  EsquemaBotEdicao,
  EsquemaBot,
  EsquemaBotEntrada,
  EsquemaCatalogo,
  EsquemaEvento,
  EsquemaListaTemplates,
  EsquemaPedidoPareamento,
  EsquemaPedidoTurno,
  EsquemaInfoDoServidor,
  EsquemaSaude,
  EsquemaTemplate,
  EsquemaTemplateEdicao,
  EsquemaTemplateEntrada,
  LIMITES,
  MOTOR_PADRAO,
  VERSAO_PROTOCOLO,
  normalizarCodigoPareamento,
} from './index';

describe('EsquemaSaude', () => {
  it('aceita só o estado', () => {
    expect(EsquemaSaude.parse({ status: 'ok' })).toEqual({ status: 'ok' });
  });

  it.each([
    ['status diferente de ok', { status: 'degradado' }],
    ['sem status', {}],
    // A rota não pede token: nada que identifique o servidor cabe na resposta.
    ['resposta com a versão do servidor', { status: 'ok', versao: '0.0.0' }],
    ['resposta com o protocolo', { status: 'ok', protocolo: 1 }],
  ])('recusa %s', (_caso, entrada) => {
    expect(EsquemaSaude.safeParse(entrada).success).toBe(false);
  });
});

describe('EsquemaInfoDoServidor', () => {
  it('aceita a versão e o protocolo atual', () => {
    const info = { versao: '0.0.0', protocolo: VERSAO_PROTOCOLO };
    expect(EsquemaInfoDoServidor.parse(info)).toEqual(info);
  });

  it.each([
    ['versão vazia', { versao: '', protocolo: 1 }],
    ['protocolo zero', { versao: '0.0.0', protocolo: 0 }],
    ['protocolo fracionário', { versao: '0.0.0', protocolo: 1.5 }],
    ['campo faltando', { versao: '0.0.0' }],
  ])('recusa %s', (_caso, entrada) => {
    expect(EsquemaInfoDoServidor.safeParse(entrada).success).toBe(false);
  });
});

describe('pareamento', () => {
  it.each([
    ['ABCD-EFGH-2345', 'ABCDEFGH2345'],
    ['abcd efgh 2345', 'ABCDEFGH2345'],
    [' abcdefgh2345 ', 'ABCDEFGH2345'],
  ])('normaliza o código "%s"', (digitado, esperado) => {
    expect(normalizarCodigoPareamento(digitado)).toBe(esperado);
    expect(EsquemaPedidoPareamento.parse({ codigo: digitado, nome: 'Celular' }).codigo).toBe(esperado);
  });

  it.each([['ABCD-EFGH-234'], ['ABCD-EFGH-23451'], ['ABCD-EFGH-2340'], ['ABCD-EFGH-234!'], ['']])(
    'recusa o código "%s"',
    (codigo) => {
      expect(EsquemaPedidoPareamento.safeParse({ codigo, nome: 'Celular' }).success).toBe(false);
    },
  );

  it('recusa nome vazio ou longo demais', () => {
    const codigo = 'ABCD-EFGH-2345';
    expect(EsquemaPedidoPareamento.safeParse({ codigo, nome: '   ' }).success).toBe(false);
    expect(EsquemaPedidoPareamento.safeParse({ codigo, nome: 'x'.repeat(LIMITES.nomeDispositivo + 1) }).success).toBe(false);
  });
});

describe('bots', () => {
  it('preenche instruções e modelo quando não vêm', () => {
    expect(EsquemaBotEntrada.parse({ nome: ' Scout ' })).toEqual({
      nome: 'Scout',
      instrucoes: '',
      modelo: null,
      motor: 'claude-code',
      esforco: null,
      acesso: null,
    });
  });

  it('o acesso do bot é a assinatura, a chave ou nulo, que segue o do motor', () => {
    expect(EsquemaBotEntrada.parse({ nome: 'Scout', acesso: 'chave' }).acesso).toBe('chave');
    expect(EsquemaBotEntrada.parse({ nome: 'Scout', acesso: 'assinatura' }).acesso).toBe('assinatura');
    expect(EsquemaBotEntrada.parse({ nome: 'Scout', acesso: null }).acesso).toBeNull();
    for (const acesso of ['api', 'Chave', '', 1, true]) {
      expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', acesso }).success, String(acesso)).toBe(false);
      expect(EsquemaBotEdicao.safeParse({ acesso }).success, String(acesso)).toBe(false);
    }
    // Na edição, ausente é "não mexer" e nulo é "voltar a seguir o motor".
    expect(EsquemaBotEdicao.parse({ acesso: 'chave' })).toEqual({ acesso: 'chave' });
    expect(EsquemaBotEdicao.parse({ acesso: null })).toEqual({ acesso: null });
    expect(EsquemaBotEdicao.parse({ nome: 'Novo' })).toEqual({ nome: 'Novo' });
  });

  it.each([['--dangerously-skip-permissions'], ['-p'], ['modelo com espaço'], ['a;b'], ['']])(
    'recusa o modelo "%s"',
    (modelo) => {
      expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', modelo }).success).toBe(false);
    },
  );

  it.each([['sonnet'], ['claude-sonnet-5-5'], ['opus[1m]'], ['provedor:modelo.v2']])('aceita o modelo "%s"', (modelo) => {
    expect(EsquemaBotEntrada.parse({ nome: 'Scout', modelo }).modelo).toBe(modelo);
  });

  it('recusa edição vazia e aceita limpar o modelo', () => {
    expect(EsquemaBotEdicao.safeParse({}).success).toBe(false);
    expect(EsquemaBotEdicao.parse({ modelo: null })).toEqual({ modelo: null });
  });

  it('cria no motor padrão, com o esforço padrão, quando a entrada não diz', () => {
    expect(EsquemaBotEntrada.parse({ nome: 'Scout' })).toMatchObject({ motor: MOTOR_PADRAO, esforco: null });
    expect(EsquemaBotEntrada.parse({ nome: 'Scout', motor: 'outro-motor', esforco: 'high' })).toMatchObject({
      motor: 'outro-motor',
      esforco: 'high',
    });
  });

  it.each([['Claude-Code'], ['-x'], ['motor x'], ['--model=x'], [''], ['m'.repeat(41)]])('recusa o motor "%s"', (motor) => {
    expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', motor }).success).toBe(false);
  });

  it.each([['High'], ['--x'], ['alto demais'], ['']])('recusa o esforço "%s"', (esforco) => {
    expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', esforco }).success).toBe(false);
  });

  it('a edição muda o esforço e não carrega o motor', () => {
    expect(EsquemaBotEdicao.parse({ esforco: 'low' })).toEqual({ esforco: 'low' });
    expect(EsquemaBotEdicao.parse({ esforco: null })).toEqual({ esforco: null });
    // O motor é da criação: numa edição ele some, e uma edição só com ele é vazia.
    expect(EsquemaBotEdicao.parse({ nome: 'Novo', motor: 'outro' })).toEqual({ nome: 'Novo' });
    expect(EsquemaBotEdicao.safeParse({ motor: 'outro' }).success).toBe(false);
  });

  it('lê o bot de um servidor anterior ao motor como bot do motor padrão', () => {
    const antigo = {
      id: 'abcdefgh12345678',
      nome: 'Scout',
      instrucoes: '',
      modelo: null,
      criadoEm: 1,
      atualizadoEm: 1,
      turnoAtivo: false,
    };
    expect(EsquemaBot.parse(antigo)).toEqual({ ...antigo, motor: MOTOR_PADRAO, esforco: null, cor: null, acesso: null });
  });

  it('aceita só as cores da lista, ou a automática', () => {
    for (const cor of CORES_DE_BOT) expect(EsquemaBotEntrada.parse({ nome: 'Scout', cor }).cor).toBe(cor);
    expect(EsquemaBotEntrada.parse({ nome: 'Scout' }).cor).toBeUndefined();
    expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', cor: null }).success).toBe(false);
    for (const cor of ['Menta', 'azul', '', '#ff0000', 'menta ']) {
      expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', cor }).success).toBe(false);
      expect(EsquemaBotEdicao.safeParse({ cor }).success).toBe(false);
    }
    expect(EsquemaBotEdicao.parse({ cor: 'rosa' })).toEqual({ cor: 'rosa' });
    expect(EsquemaBotEdicao.parse({ cor: null })).toEqual({ cor: null });
  });

  it('lê do servidor uma cor que este cliente não conhece', () => {
    const bot = { id: 'abcdefgh12345678', nome: 'Scout', instrucoes: '', modelo: null, criadoEm: 1, atualizadoEm: 1, turnoAtivo: false };
    expect(EsquemaBot.parse({ ...bot, cor: 'turquesa' }).cor).toBe('turquesa');
    expect(EsquemaBot.safeParse({ ...bot, cor: '--x' }).success).toBe(false);
  });

  it('recusa instruções acima do limite', () => {
    const instrucoes = 'x'.repeat(LIMITES.instrucoes + 1);
    expect(EsquemaBotEntrada.safeParse({ nome: 'Scout', instrucoes }).success).toBe(false);
  });
});

describe('catálogo', () => {
  const claude = {
    id: 'claude-code',
    nome: 'Claude Code',
    familia: 'agente',
    modelos: [{ id: 'opus', nome: 'Opus' }],
    esforcos: [{ id: 'high', nome: 'Alto' }],
    papeis: ['worker'],
    pronto: true,
  };

  it('aceita um motor com modelos, esforços e papéis', () => {
    expect(EsquemaCatalogo.parse({ motores: [claude] })).toEqual({ motores: [claude] });
    expect(EsquemaCatalogo.parse({ motores: [] })).toEqual({ motores: [] });
  });

  it.each([
    ['família desconhecida', { ...claude, familia: 'outra' }],
    ['papel desconhecido', { ...claude, papeis: ['chefe'] }],
    ['modelo sugerido com cara de opção', { ...claude, modelos: [{ id: '--x', nome: 'X' }] }],
    ['modelo sugerido sem nome', { ...claude, modelos: [{ id: 'opus', nome: '' }] }],
    ['esforço fora do formato', { ...claude, esforcos: [{ id: 'Alto', nome: 'Alto' }] }],
    ['sem o campo pronto', { ...claude, pronto: undefined }],
  ])('recusa %s', (_caso, motor) => {
    expect(EsquemaCatalogo.safeParse({ motores: [motor] }).success).toBe(false);
  });
});

describe('conversa e eventos', () => {
  it('apara o texto do turno e recusa texto vazio ou longo demais', () => {
    expect(EsquemaPedidoTurno.parse({ texto: '  oi  ' })).toEqual({ texto: 'oi' });
    expect(EsquemaPedidoTurno.safeParse({ texto: '   ' }).success).toBe(false);
    expect(EsquemaPedidoTurno.safeParse({ texto: 'x'.repeat(LIMITES.texto + 1) }).success).toBe(false);
  });

  it('distingue os eventos pelo tipo', () => {
    const id = 'abcdefgh12345678';
    expect(EsquemaEvento.parse({ tipo: 'texto', botId: id, mensagemId: id, posicao: 0, trecho: 'oi' }).tipo).toBe('texto');
    expect(EsquemaEvento.safeParse({ tipo: 'texto', botId: id, mensagemId: id, trecho: 'oi' }).success).toBe(false);
    expect(EsquemaEvento.safeParse({ tipo: 'texto', botId: id, mensagemId: id, posicao: -1, trecho: 'oi' }).success).toBe(false);
    expect(EsquemaEvento.parse({ tipo: 'ressincronizar' }).tipo).toBe('ressincronizar');
    expect(EsquemaEvento.safeParse({ tipo: 'texto', botId: id }).success).toBe(false);
    expect(EsquemaEvento.safeParse({ tipo: 'desconhecido' }).success).toBe(false);
  });
});

describe('aprovações', () => {
  const id = 'abcdefgh12345678';
  const aprovacao = {
    id,
    botId: id,
    mensagemId: id,
    ferramenta: 'Bash',
    resumo: 'echo oi',
    estado: 'pendente',
    criadaEm: 1,
    resolvidaEm: null,
  };

  it('aceita um pedido pendente e os eventos que o carregam', () => {
    expect(EsquemaAprovacao.parse(aprovacao)).toEqual(aprovacao);
    expect(EsquemaEvento.parse({ tipo: 'aprovacao_pedida', aprovacao }).tipo).toBe('aprovacao_pedida');
    const resolvida = { ...aprovacao, estado: 'aprovada', resolvidaEm: 2 };
    expect(EsquemaEvento.parse({ tipo: 'aprovacao_resolvida', aprovacao: resolvida }).tipo).toBe('aprovacao_resolvida');
  });

  it('recusa estado desconhecido, ferramenta vazia e resumo acima do limite', () => {
    expect(EsquemaAprovacao.safeParse({ ...aprovacao, estado: 'talvez' }).success).toBe(false);
    expect(EsquemaAprovacao.safeParse({ ...aprovacao, ferramenta: '' }).success).toBe(false);
    const resumo = 'x'.repeat(LIMITES.resumoAprovacao + 1);
    expect(EsquemaAprovacao.safeParse({ ...aprovacao, resumo }).success).toBe(false);
  });

  it('só aceita aprovar ou negar como decisão', () => {
    expect(EsquemaDecisaoAprovacao.parse({ decisao: 'aprovar' })).toEqual({ decisao: 'aprovar' });
    expect(EsquemaDecisaoAprovacao.parse({ decisao: 'negar' })).toEqual({ decisao: 'negar' });
    expect(EsquemaDecisaoAprovacao.safeParse({ decisao: 'allow' }).success).toBe(false);
    expect(EsquemaDecisaoAprovacao.safeParse({}).success).toBe(false);
  });
});

describe('templates', () => {
  const template = { id: 'abcdefgh12345678', nome: 'Revisor', instrucoes: 'Leia o que mudou.', criadoEm: 1, atualizadoEm: 2 };

  it('apara o nome e preenche as instruções que não vêm', () => {
    expect(EsquemaTemplateEntrada.parse({ nome: ' Revisor ' })).toEqual({ nome: 'Revisor', instrucoes: '' });
  });

  it('recusa nome vazio ou acima do limite e instruções acima do limite', () => {
    expect(EsquemaTemplateEntrada.safeParse({ nome: '   ' }).success).toBe(false);
    expect(EsquemaTemplateEntrada.safeParse({ nome: 'n'.repeat(LIMITES.nomeTemplate) }).success).toBe(true);
    expect(EsquemaTemplateEntrada.safeParse({ nome: 'n'.repeat(LIMITES.nomeTemplate + 1) }).success).toBe(false);
    expect(EsquemaTemplateEntrada.safeParse({ nome: 'Revisor', instrucoes: 'x'.repeat(LIMITES.instrucoes + 1) }).success).toBe(false);
  });

  it('recusa edição vazia e aceita mudar um campo só', () => {
    expect(EsquemaTemplateEdicao.safeParse({}).success).toBe(false);
    expect(EsquemaTemplateEdicao.parse({ instrucoes: '' })).toEqual({ instrucoes: '' });
    expect(EsquemaTemplateEdicao.parse({ nome: ' Programador ' })).toEqual({ nome: 'Programador' });
  });

  it('aceita o template e os eventos que o carregam', () => {
    expect(EsquemaTemplate.parse(template)).toEqual(template);
    expect(EsquemaListaTemplates.parse({ templates: [template] }).templates).toHaveLength(1);
    expect(EsquemaEvento.parse({ tipo: 'template_salvo', template }).tipo).toBe('template_salvo');
    expect(EsquemaEvento.parse({ tipo: 'template_apagado', templateId: template.id })).toEqual({
      tipo: 'template_apagado',
      templateId: template.id,
    });
    expect(EsquemaEvento.safeParse({ tipo: 'template_apagado', templateId: 'curto' }).success).toBe(false);
  });
});
