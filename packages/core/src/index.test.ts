import { describe, expect, it } from 'vitest';
import {
  CORES_DE_BOT,
  EsquemaAmbiente,
  EsquemaAmbienteEdicao,
  EsquemaAmbienteEntrada,
  EsquemaAprovacao,
  EsquemaDecisaoAprovacao,
  EsquemaBotEdicao,
  EsquemaBot,
  EsquemaBotEntrada,
  EsquemaCatalogo,
  EsquemaColunaDaTarefa,
  EsquemaEsteira,
  EsquemaEvento,
  EsquemaListaAmbientes,
  EsquemaListaPassagens,
  EsquemaListaTarefas,
  EsquemaListaTarefasArquivadas,
  EsquemaListaTemplates,
  EsquemaMensagem,
  EsquemaMovimentoDaTarefa,
  EsquemaPassagemDaTarefa,
  EsquemaPedidoPareamento,
  EsquemaPedidoTurno,
  EsquemaInfoDoServidor,
  EsquemaSaude,
  EsquemaTarefa,
  EsquemaGastoDaTarefa,
  GASTO_ZERADO,
  EsquemaTarefaEdicao,
  EsquemaTarefaEntrada,
  EsquemaTemplate,
  EsquemaTemplateEdicao,
  EsquemaTemplateEntrada,
  LIMITES,
  REVISOES_DE_TEMPLATE,
  revisaoCompleta,
  MOTOR_PADRAO,
  PRIORIDADE_PADRAO,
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
    expect(EsquemaBot.parse(antigo)).toEqual({ ...antigo, motor: MOTOR_PADRAO, esforco: null, cor: null, acesso: null, tarefaAtiva: null });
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

  it('diz qual tarefa o bot roda, e recusa o que não é id de tarefa', () => {
    const bot = { id: 'abcdefgh12345678', nome: 'Scout', instrucoes: '', modelo: null, criadoEm: 1, atualizadoEm: 1, turnoAtivo: true };
    expect(EsquemaBot.parse({ ...bot, tarefaAtiva: 'tarefa0000000001' }).tarefaAtiva).toBe('tarefa0000000001');
    expect(EsquemaBot.parse({ ...bot, tarefaAtiva: null }).tarefaAtiva).toBeNull();
    expect(EsquemaBot.safeParse({ ...bot, tarefaAtiva: 'curto' }).success).toBe(false);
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

  it('a mensagem de um servidor anterior às tarefas é da conversa do bot', () => {
    const id = 'abcdefgh12345678';
    const antiga = { id, botId: id, seq: 1, papel: 'bot', texto: 'oi', estado: 'completa', criadaEm: 1 };
    expect(EsquemaMensagem.parse(antiga)).toEqual({ ...antiga, tarefaId: null });
    expect(EsquemaMensagem.parse({ ...antiga, tarefaId: 'tarefa0000000001' }).tarefaId).toBe('tarefa0000000001');
    expect(EsquemaMensagem.safeParse({ ...antiga, tarefaId: 'curto' }).success).toBe(false);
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
    // O pedido de um servidor anterior às tarefas não diz a tarefa: é da conversa do bot.
    expect(EsquemaAprovacao.parse(aprovacao)).toEqual({ ...aprovacao, tarefaId: null });
    expect(EsquemaAprovacao.parse({ ...aprovacao, tarefaId: id }).tarefaId).toBe(id);
    expect(EsquemaAprovacao.safeParse({ ...aprovacao, tarefaId: 'curto' }).success).toBe(false);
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
  const idBot = 'bot0000000000001';
  const idTpl = 'tpl0000000000002';
  const template = {
    id: 'abcdefgh12345678',
    nome: 'Revisor',
    instrucoes: 'Leia o que mudou.',
    revisao: 'nenhuma',
    revisorBotId: null,
    revisorTemplateId: null,
    criadoEm: 1,
    atualizadoEm: 2,
  };

  it('apara o nome e preenche as instruções, a revisão e o revisor que não vêm', () => {
    expect(EsquemaTemplateEntrada.parse({ nome: ' Revisor ' })).toEqual({
      nome: 'Revisor',
      instrucoes: '',
      revisao: 'nenhuma',
      revisorBotId: null,
      revisorTemplateId: null,
    });
  });

  it('a revisão do template é uma das que o servidor sabe fazer', () => {
    expect(REVISOES_DE_TEMPLATE).toEqual(['nenhuma', 'juiz', 'bot']);
    expect(EsquemaTemplateEntrada.parse({ nome: 'Revisor', revisao: 'juiz' })).toMatchObject({
      revisao: 'juiz',
      revisorBotId: null,
      revisorTemplateId: null,
    });
    expect(EsquemaTemplateEntrada.parse({ nome: 'Programador', revisao: 'bot', revisorBotId: idBot })).toEqual({
      nome: 'Programador',
      instrucoes: '',
      revisao: 'bot',
      revisorBotId: idBot,
      revisorTemplateId: null,
    });
    expect(
      EsquemaTemplateEntrada.parse({ nome: 'Programador', revisao: 'bot', revisorBotId: idBot, revisorTemplateId: idTpl }),
    ).toEqual({
      nome: 'Programador',
      instrucoes: '',
      revisao: 'bot',
      revisorBotId: idBot,
      revisorTemplateId: idTpl,
    });
    expect(EsquemaTemplateEdicao.parse({ revisao: 'juiz' })).toEqual({ revisao: 'juiz' });
    expect(EsquemaTemplateEdicao.parse({ revisao: 'bot', revisorBotId: idBot, revisorTemplateId: null })).toEqual({
      revisao: 'bot',
      revisorBotId: idBot,
      revisorTemplateId: null,
    });
    for (const revisao of ['pessoa', 'Bot', 'Juiz', '', null, 1]) {
      expect(EsquemaTemplateEntrada.safeParse({ nome: 'Revisor', revisao }).success, String(revisao)).toBe(false);
      expect(EsquemaTemplateEdicao.safeParse({ revisao }).success, String(revisao)).toBe(false);
    }
    // Na resposta a revisão é texto: o app antigo que a lê não quebra com uma revisão que ele não conhece.
    expect(EsquemaTemplate.parse({ ...template, revisao: 'revisao_de_amanha' }).revisao).toBe('revisao_de_amanha');
    expect(EsquemaTemplate.parse({ ...template, revisao: 'bot', revisorBotId: idBot, revisorTemplateId: idTpl })).toEqual({
      ...template,
      revisao: 'bot',
      revisorBotId: idBot,
      revisorTemplateId: idTpl,
    });
    expect(EsquemaTemplate.safeParse({ ...template, revisao: 'Com Maiúscula' }).success).toBe(false);
    expect(EsquemaTemplate.safeParse({ ...template, revisorBotId: 'curto' }).success).toBe(false);
    expect(EsquemaTemplate.safeParse({ ...template, revisorTemplateId: 'curto' }).success).toBe(false);
    // E o servidor antigo, que não manda revisão nem revisor, é lido como sem revisão.
    expect(EsquemaTemplate.parse({ id: template.id, nome: template.nome, instrucoes: template.instrucoes, criadoEm: 1, atualizadoEm: 2 })).toEqual(template);
    expect(
      EsquemaTemplate.parse({ id: template.id, nome: template.nome, instrucoes: template.instrucoes, revisao: 'juiz', criadoEm: 1, atualizadoEm: 2 }),
    ).toEqual({ ...template, revisao: 'juiz' });
  });

  it('a revisão fecha quando bot traz o revisor e as outras não trazem', () => {
    expect(revisaoCompleta({ revisao: 'nenhuma', revisorBotId: null, revisorTemplateId: null })).toBe(true);
    expect(revisaoCompleta({ revisao: 'juiz', revisorBotId: null, revisorTemplateId: null })).toBe(true);
    expect(revisaoCompleta({ revisao: 'bot', revisorBotId: idBot, revisorTemplateId: null })).toBe(true);
    expect(revisaoCompleta({ revisao: 'bot', revisorBotId: idBot, revisorTemplateId: idTpl })).toBe(true);
    expect(revisaoCompleta({ revisao: 'bot', revisorBotId: null, revisorTemplateId: null })).toBe(false);
    expect(revisaoCompleta({ revisao: 'bot', revisorBotId: null, revisorTemplateId: idTpl })).toBe(false);
    expect(revisaoCompleta({ revisao: 'nenhuma', revisorBotId: idBot, revisorTemplateId: null })).toBe(false);
    expect(revisaoCompleta({ revisao: 'juiz', revisorBotId: null, revisorTemplateId: idTpl })).toBe(false);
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
    expect(EsquemaTemplateEdicao.parse({ revisorBotId: null })).toEqual({ revisorBotId: null });
    expect(EsquemaTemplateEdicao.parse({ revisorTemplateId: null })).toEqual({ revisorTemplateId: null });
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

describe('ambientes', () => {
  const ambiente = { id: 'abcdefgh12345678', nome: 'Site', criadoEm: 1, atualizadoEm: 2 };

  it('apara o nome e recusa o vazio e o que passa do limite, na criação e na edição', () => {
    for (const esquema of [EsquemaAmbienteEntrada, EsquemaAmbienteEdicao]) {
      expect(esquema.parse({ nome: ' Site ' })).toEqual({ nome: 'Site' });
      expect(esquema.safeParse({ nome: '   ' }).success).toBe(false);
      expect(esquema.safeParse({}).success).toBe(false);
      expect(esquema.safeParse({ nome: 'n'.repeat(LIMITES.nomeAmbiente) }).success).toBe(true);
      expect(esquema.safeParse({ nome: 'n'.repeat(LIMITES.nomeAmbiente + 1) }).success).toBe(false);
    }
  });

  it('aceita o ambiente, a lista e os eventos que o carregam', () => {
    expect(EsquemaAmbiente.parse(ambiente)).toEqual(ambiente);
    expect(EsquemaListaAmbientes.parse({ ambientes: [ambiente] }).ambientes).toHaveLength(1);
    expect(EsquemaEvento.parse({ tipo: 'ambiente_salvo', ambiente }).tipo).toBe('ambiente_salvo');
    expect(EsquemaEvento.parse({ tipo: 'ambiente_apagado', ambienteId: ambiente.id })).toEqual({ tipo: 'ambiente_apagado', ambienteId: ambiente.id });
    expect(EsquemaEvento.safeParse({ tipo: 'ambiente_apagado', ambienteId: 'curto' }).success).toBe(false);
    // O ambiente não diz a pasta: ela sai do id, no servidor.
    expect(Object.keys(EsquemaAmbiente.shape).sort()).toEqual(['atualizadoEm', 'criadoEm', 'id', 'nome']);
  });
});

describe('tarefas', () => {
  const id = 'abcdefgh12345678';
  const tarefa = {
    canal: null,
    id,
    ambienteId: id,
    botId: id,
    templateId: null,
    titulo: 'Trocar o rodapé',
    descricao: '',
    prioridade: 1,
    coluna: 'backlog',
    desfecho: null,
    tentativas: 0,
    gasto: { duracaoMs: 0, custoUsd: null, tokensEntrada: null, tokensSaida: null },
    prontaEm: null,
    arquivadaEm: null,
    criadaEm: 1,
    atualizadaEm: 1,
    rotinaId: null,
  };

  it('a tarefa diz a rotina que a criou; a de um servidor anterior ao campo não é de rotina nenhuma', () => {
    expect(EsquemaTarefa.parse({ ...tarefa, rotinaId: 'rotina0000000001' }).rotinaId).toBe('rotina0000000001');
    const antiga: Record<string, unknown> = { ...tarefa };
    delete antiga.rotinaId;
    expect(EsquemaTarefa.parse(antiga)).toEqual(tarefa);
    expect(EsquemaTarefa.safeParse({ ...tarefa, rotinaId: 'curto' }).success).toBe(false);
  });

  it('a entrada preenche o template, a descrição e a prioridade que não vêm', () => {
    expect(EsquemaTarefaEntrada.parse({ botId: id, titulo: ' Trocar o rodapé ' })).toEqual({
      botId: id,
      templateId: null,
      titulo: 'Trocar o rodapé',
      descricao: '',
      prioridade: PRIORIDADE_PADRAO,
    });
    expect(PRIORIDADE_PADRAO).toBeLessThanOrEqual(LIMITES.prioridadeMaxima);
  });

  it('recusa título vazio ou longo, descrição longa, prioridade fora da faixa e bot que não é id', () => {
    const base = { botId: id, titulo: 'Tarefa' };
    expect(EsquemaTarefaEntrada.safeParse({ ...base, titulo: '   ' }).success).toBe(false);
    expect(EsquemaTarefaEntrada.safeParse({ ...base, titulo: 't'.repeat(LIMITES.tituloTarefa) }).success).toBe(true);
    expect(EsquemaTarefaEntrada.safeParse({ ...base, titulo: 't'.repeat(LIMITES.tituloTarefa + 1) }).success).toBe(false);
    expect(EsquemaTarefaEntrada.safeParse({ ...base, descricao: 'd'.repeat(LIMITES.descricaoTarefa) }).success).toBe(true);
    expect(EsquemaTarefaEntrada.safeParse({ ...base, descricao: 'd'.repeat(LIMITES.descricaoTarefa + 1) }).success).toBe(false);
    for (const prioridade of [-1, LIMITES.prioridadeMaxima + 1, 1.5, '1']) {
      expect(EsquemaTarefaEntrada.safeParse({ ...base, prioridade }).success, String(prioridade)).toBe(false);
    }
    expect(EsquemaTarefaEntrada.parse({ ...base, prioridade: 0 }).prioridade).toBe(0);
    expect(EsquemaTarefaEntrada.parse({ ...base, prioridade: LIMITES.prioridadeMaxima }).prioridade).toBe(LIMITES.prioridadeMaxima);
    expect(EsquemaTarefaEntrada.safeParse({ titulo: 'Tarefa' }).success).toBe(false);
    expect(EsquemaTarefaEntrada.safeParse({ ...base, botId: '../../etc' }).success).toBe(false);
    expect(EsquemaTarefaEntrada.safeParse({ ...base, templateId: 'curto' }).success).toBe(false);
  });

  it('o título, a descrição e a frase da nova tentativa cabem juntos no texto de um turno', () => {
    expect(LIMITES.tituloTarefa + LIMITES.descricaoTarefa + 1000).toBeLessThan(LIMITES.texto);
  });

  it('a edição recusa a vazia, e distingue não mexer no template de tirá-lo', () => {
    expect(EsquemaTarefaEdicao.safeParse({}).success).toBe(false);
    expect(EsquemaTarefaEdicao.parse({ prioridade: 3 })).toEqual({ prioridade: 3 });
    expect(EsquemaTarefaEdicao.parse({ templateId: null })).toEqual({ templateId: null });
    expect(EsquemaTarefaEdicao.parse({ titulo: ' Novo ' })).toEqual({ titulo: 'Novo' });
    // A coluna, o ambiente e o desfecho não se editam: somem, e uma edição só com eles é vazia.
    expect(EsquemaTarefaEdicao.parse({ titulo: 'Novo', coluna: 'concluida', ambienteId: id })).toEqual({ titulo: 'Novo' });
    expect(EsquemaTarefaEdicao.safeParse({ coluna: 'concluida' }).success).toBe(false);
  });

  it('mover só aceita as colunas para onde a pessoa move: Backlog, Pronta e, para aprovar a revisão, Concluída', () => {
    expect(EsquemaMovimentoDaTarefa.parse({ para: 'backlog' })).toEqual({ para: 'backlog' });
    expect(EsquemaMovimentoDaTarefa.parse({ para: 'pronta' })).toEqual({ para: 'pronta' });
    expect(EsquemaMovimentoDaTarefa.parse({ para: 'concluida' })).toEqual({ para: 'concluida' });
    expect(EsquemaMovimentoDaTarefa.parse({ para: 'concluida', tentativa: 2 })).toEqual({ para: 'concluida', tentativa: 2 });
    for (const tentativa of [0, -1, 1.5, null, '1']) {
      expect(EsquemaMovimentoDaTarefa.safeParse({ para: 'concluida', tentativa }).success).toBe(false);
    }
    for (const para of ['rodando', 'revisao', 'falhou', 'arquivada', '', null]) {
      expect(EsquemaMovimentoDaTarefa.safeParse({ para }).success, String(para)).toBe(false);
    }
    expect(EsquemaMovimentoDaTarefa.safeParse({}).success).toBe(false);
  });

  it('agrupa as etapas válidas e aceita tarefa avulsa de um servidor anterior', () => {
    expect(EsquemaTarefa.parse({ ...tarefa, canal: undefined }).canal).toBeNull();
    const canal = { pedidoId: tarefa.id, etapa: LIMITES.etapasDoCanal };
    expect(EsquemaTarefa.parse({ ...tarefa, canal }).canal).toEqual(canal);
    const agendado = { ...canal, deRotina: true };
    expect(EsquemaTarefa.parse({ ...tarefa, rotinaId: null, canal: agendado }).canal).toEqual(agendado);
    expect(EsquemaTarefa.safeParse({ ...tarefa, canal: { ...canal, deRotina: 'sim' } }).success).toBe(false);
    for (const etapa of [0, 1.5, LIMITES.etapasDoCanal + 1]) {
      expect(EsquemaTarefa.safeParse({ ...tarefa, canal: { ...canal, etapa } }).success).toBe(false);
    }
  });

  it('a tarefa aceita as seis colunas, a de revisão inclusive, e um desfecho que o cliente não conhece', () => {
    expect(EsquemaTarefa.parse(tarefa)).toEqual(tarefa);
    for (const coluna of EsquemaColunaDaTarefa.options) expect(EsquemaTarefa.parse({ ...tarefa, coluna }).coluna).toBe(coluna);
    expect(EsquemaColunaDaTarefa.options).toEqual(['backlog', 'pronta', 'rodando', 'revisao', 'falhou', 'concluida']);
    expect(EsquemaTarefa.safeParse({ ...tarefa, coluna: 'arquivada' }).success).toBe(false);
    expect(EsquemaTarefa.parse({ ...tarefa, desfecho: 'desfecho_de_amanha' }).desfecho).toBe('desfecho_de_amanha');
    for (const desfecho of ['Completa', 'com espaço', '', '1x', 'x'.repeat(41)]) {
      expect(EsquemaTarefa.safeParse({ ...tarefa, desfecho }).success, desfecho).toBe(false);
    }
    expect(EsquemaListaTarefas.parse({ tarefas: [tarefa] }).tarefas).toHaveLength(1);
    expect(EsquemaListaTarefasArquivadas.parse({ tarefas: [{ ...tarefa, arquivadaEm: 10 }], temMais: true })).toEqual({
      tarefas: [{ ...tarefa, arquivadaEm: 10 }],
      temMais: true,
    });
    expect(EsquemaListaTarefasArquivadas.safeParse({ tarefas: [] }).success).toBe(false);
    // A sessão do motor é do servidor: a tarefa do contrato não tem onde levá-la.
    expect(Object.keys(EsquemaTarefa.shape)).not.toContain('sessaoMotor');
  });

  it('a tarefa leva o que gastou; a de um servidor anterior ao campo é lida sem nada medido', () => {
    const gasto = { duracaoMs: 93_000, custoUsd: 0.4275, tokensEntrada: 18_400, tokensSaida: 2100 };
    expect(EsquemaTarefa.parse({ ...tarefa, gasto }).gasto).toEqual(gasto);
    // O motor que não informa custo nem tokens deixa os três sem número, com a duração que o servidor mediu.
    expect(EsquemaTarefa.parse({ ...tarefa, gasto: { ...GASTO_ZERADO, duracaoMs: 1200 } }).gasto).toEqual({
      duracaoMs: 1200,
      custoUsd: null,
      tokensEntrada: null,
      tokensSaida: null,
    });

    // O servidor antigo não manda o campo: nada foi medido, e o custo não vira zero.
    const antiga: Record<string, unknown> = { ...tarefa };
    delete antiga.gasto;
    expect(EsquemaTarefa.parse(antiga)).toEqual(tarefa);
    expect(EsquemaTarefa.parse(antiga).gasto).toEqual(GASTO_ZERADO);
    // Cada tarefa lida fica com o gasto dela: mexer no de uma não mexe no padrão nem no de outra.
    const lida = EsquemaTarefa.parse(antiga);
    lida.gasto.duracaoMs = 5;
    expect(EsquemaTarefa.parse(antiga).gasto).toEqual(GASTO_ZERADO);
    expect(GASTO_ZERADO).toEqual({ duracaoMs: 0, custoUsd: null, tokensEntrada: null, tokensSaida: null });
    expect(EsquemaEvento.parse({ tipo: 'tarefa_salva', tarefa: antiga })).toEqual({ tipo: 'tarefa_salva', tarefa });

    // O gasto que vem tem de vir inteiro e dentro do que se mede: nada negativo, e duração e tokens sem fração.
    for (const errado of [
      { ...gasto, duracaoMs: -1 },
      { ...gasto, duracaoMs: 1.5 },
      { ...gasto, duracaoMs: null },
      { ...gasto, custoUsd: -0.01 },
      { ...gasto, custoUsd: '0.4' },
      { ...gasto, custoUsd: Number.POSITIVE_INFINITY },
      { ...gasto, tokensEntrada: 1.5 },
      { ...gasto, tokensSaida: -2 },
      { duracaoMs: 10, custoUsd: null, tokensEntrada: null },
      null,
      7,
    ]) {
      expect(EsquemaTarefa.safeParse({ ...tarefa, gasto: errado }).success, JSON.stringify(errado)).toBe(false);
    }
    expect(EsquemaGastoDaTarefa.parse({ ...gasto, custoUsd: 0 }).custoUsd).toBe(0);
  });

  it('a passagem leva de onde e para onde, e a de criação não vem de coluna nenhuma', () => {
    const passagem = { id, tarefaId: id, seq: 1, de: null, para: 'backlog', causa: 'criada', mensagemId: null, nota: null, criadaEm: 1 };
    expect(EsquemaPassagemDaTarefa.parse(passagem)).toEqual(passagem);
    // O servidor antigo não manda a nota: é lida como passagem sem nota.
    expect(EsquemaPassagemDaTarefa.parse({ id, tarefaId: id, seq: 1, de: null, para: 'backlog', causa: 'criada', mensagemId: null, criadaEm: 1 })).toEqual(passagem);
    // A revisão que para na pessoa deixa uma passagem que não muda de coluna, com o que o juiz disse.
    const parada = { ...passagem, seq: 5, de: 'revisao', para: 'revisao', causa: 'revisao_sem_acordo', nota: 'Falta o teste.' };
    expect(EsquemaPassagemDaTarefa.parse(parada)).toEqual(parada);
    expect(EsquemaPassagemDaTarefa.safeParse({ ...parada, nota: 'n'.repeat(LIMITES.notaDaPassagem) }).success).toBe(true);
    expect(EsquemaPassagemDaTarefa.safeParse({ ...parada, nota: 'n'.repeat(LIMITES.notaDaPassagem + 1) }).success).toBe(false);
    expect(EsquemaPassagemDaTarefa.parse({ ...passagem, seq: 2, de: 'pronta', para: 'rodando', causa: 'fila', mensagemId: id }).mensagemId).toBe(id);
    expect(EsquemaPassagemDaTarefa.safeParse({ ...passagem, seq: 0 }).success).toBe(false);
    expect(EsquemaPassagemDaTarefa.safeParse({ ...passagem, para: 'arquivada' }).success).toBe(false);
    expect(EsquemaPassagemDaTarefa.safeParse({ ...passagem, causa: 'Com Maiúscula' }).success).toBe(false);
    expect(EsquemaListaPassagens.parse({ passagens: [passagem] }).passagens).toHaveLength(1);
  });

  it('aceita os eventos da tarefa, do turno dela e da esteira', () => {
    const mensagem = { id, botId: id, seq: 2, papel: 'bot', texto: 'feito', estado: 'completa', criadaEm: 1, tarefaId: id };
    expect(EsquemaEvento.parse({ tipo: 'tarefa_salva', tarefa }).tipo).toBe('tarefa_salva');
    expect(EsquemaEvento.parse({ tipo: 'tarefa_turno_iniciado', tarefaId: id, botId: id, mensagemId: id }).tipo).toBe('tarefa_turno_iniciado');
    expect(EsquemaEvento.parse({ tipo: 'tarefa_texto', tarefaId: id, mensagemId: id, posicao: 0, trecho: 'oi' }).tipo).toBe('tarefa_texto');
    expect(EsquemaEvento.safeParse({ tipo: 'tarefa_texto', tarefaId: id, mensagemId: id, posicao: -1, trecho: 'oi' }).success).toBe(false);
    expect(EsquemaEvento.parse({ tipo: 'tarefa_turno_terminado', tarefaId: id, mensagem })).toEqual({ tipo: 'tarefa_turno_terminado', tarefaId: id, mensagem });
    expect(EsquemaEvento.safeParse({ tipo: 'tarefa_turno_terminado', mensagem }).success).toBe(false);
    expect(EsquemaEvento.parse({ tipo: 'esteira_mudou', andando: false })).toEqual({ tipo: 'esteira_mudou', andando: false });
    expect(EsquemaEsteira.parse({ andando: true })).toEqual({ andando: true });
    expect(EsquemaEsteira.safeParse({}).success).toBe(false);
  });
});
