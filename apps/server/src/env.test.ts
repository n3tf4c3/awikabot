import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { ambienteDoMotor, EnvInvalida, lerEnv, lerEnvDoGancho, lerGoogleMcpAtivo, lerPastaDoBot } from './env';

describe('lerEnv', () => {
  it('usa loopback, a porta padrão e o motor real quando nada é informado', () => {
    expect(lerEnv({})).toEqual({
      NODE_ENV: 'development',
      AWIKA_HOST: '127.0.0.1',
      AWIKA_PORTA: 8790,
      AWIKA_PORTA_GANCHO: 8791,
      AWIKA_DADOS: './dados',
      AWIKA_MOTOR: 'claude-code',
      AWIKA_TERMINAL: 'aprovacao',
      AWIKA_ISOLAMENTO: 'local',
      AWIKA_RENOVAR_ASSINATURAS: 'nao',
      AWIKA_REDE_MOTOR: 'nenhuma',
      AWIKA_CLAUDE_BIN: 'claude',
      AWIKA_CODEX_BIN: 'codex',
      AWIKA_AGY_BIN: 'agy',
      AWIKA_MOTORES_EM_PROVA: [],
      AWIKA_TURNOS_SIMULTANEOS: 4,
      AWIKA_GANCHO: 'opcao',
      AWIKA_AVISO_PUSH: 'expo',
      AWIKA_JUIZ_MOTOR: 'claude-code',
      AWIKA_JUIZ_MODELO: null,
      AWIKA_JUIZ_ESFORCO: null,
      AWIKA_GOOGLE_CLIENT_ID: null,
      AWIKA_GOOGLE_CLIENT_SECRET: null,
    });
  });

  it('aceita fechar o terminal e recusa configuração desconhecida', () => {
    expect(lerEnv({ AWIKA_TERMINAL: 'bloqueado' }).AWIKA_TERMINAL).toBe('bloqueado');
    expect(() => lerEnv({ AWIKA_TERMINAL: 'liberado' })).toThrow(EnvInvalida);
  });

  it('lê os valores informados', () => {
    const env = lerEnv({
      NODE_ENV: 'production',
      AWIKA_HOST: '0.0.0.0',
      AWIKA_PORTA: '9000',
      AWIKA_DADOS: '/data',
      AWIKA_TURNOS_SIMULTANEOS: '2',
    });
    expect(env).toMatchObject({ AWIKA_HOST: '0.0.0.0', AWIKA_PORTA: 9000, AWIKA_DADOS: '/data', AWIKA_TURNOS_SIMULTANEOS: 2 });
  });

  it.each([['0'], ['65536'], ['abc'], ['80.5'], ['']])('recusa a porta "%s"', (porta) => {
    expect(() => lerEnv({ AWIKA_PORTA: porta })).toThrow(EnvInvalida);
  });

  it.each([['0'], ['17'], ['muitos']])('recusa o limite de turnos "%s"', (limite) => {
    expect(() => lerEnv({ AWIKA_TURNOS_SIMULTANEOS: limite })).toThrow(EnvInvalida);
  });

  it('recusa a porta do gancho igual à porta da API', () => {
    try {
      lerEnv({ AWIKA_PORTA: '9000', AWIKA_PORTA_GANCHO: '9000' });
      expect.unreachable('devia ter recusado');
    } catch (erro) {
      expect((erro as EnvInvalida).campos).toEqual(['AWIKA_PORTA_GANCHO']);
    }
  });

  it('recusa o motor simulado em produção e o aceita fora dela', () => {
    expect(() => lerEnv({ NODE_ENV: 'production', AWIKA_MOTOR: 'simulado' })).toThrow(EnvInvalida);
    expect(lerEnv({ NODE_ENV: 'test', AWIKA_MOTOR: 'simulado' }).AWIKA_MOTOR).toBe('simulado');
  });

  it('lê os motores em prova, e só aceita os do catálogo', () => {
    expect(lerEnv({ AWIKA_MOTORES_EM_PROVA: ' codex , ' }).AWIKA_MOTORES_EM_PROVA).toEqual(['codex']);
    expect(lerEnv({ AWIKA_MOTORES_EM_PROVA: 'antigravity' }).AWIKA_MOTORES_EM_PROVA).toEqual(['antigravity']);
    for (const lista of ['gemini-cli', 'codex,--model=x', 'Codex']) {
      try {
        lerEnv({ AWIKA_MOTORES_EM_PROVA: lista });
        expect.unreachable('devia ter recusado');
      } catch (erro) {
        expect((erro as EnvInvalida).campos).toEqual(['AWIKA_MOTORES_EM_PROVA']);
      }
    }
  });

  it.each([['expo'], ['desligado'], ['https://servico.teste/push'], ['http://127.0.0.1:9999/push'], ['http://localhost:9999/push']])(
    'aceita o aviso push "%s"',
    (valor) => {
      expect(lerEnv({ AWIKA_AVISO_PUSH: valor }).AWIKA_AVISO_PUSH).toBe(valor);
    },
  );

  it.each([['http://servico.teste/push'], ['ftp://servico.teste'], ['https://usuario:senha@servico.teste/push'], ['ligado'], ['']])(
    'recusa o aviso push "%s"',
    (valor) => {
      expect(() => lerEnv({ AWIKA_AVISO_PUSH: valor })).toThrow(EnvInvalida);
    },
  );

  it('lê o motor, o modelo e o esforço do juiz, e trata o vazio como não informado', () => {
    expect(lerEnv({ AWIKA_JUIZ_MOTOR: 'codex', AWIKA_JUIZ_MODELO: ' gpt-6.2-sol ', AWIKA_JUIZ_ESFORCO: 'high' })).toMatchObject({
      AWIKA_JUIZ_MOTOR: 'codex',
      AWIKA_JUIZ_MODELO: 'gpt-6.2-sol',
      AWIKA_JUIZ_ESFORCO: 'high',
    });
    // O compose entrega a variável vazia quando ela não está no `.env`: vale o padrão do motor.
    expect(lerEnv({ AWIKA_JUIZ_MODELO: '', AWIKA_JUIZ_ESFORCO: '  ' })).toMatchObject({ AWIKA_JUIZ_MODELO: null, AWIKA_JUIZ_ESFORCO: null });
  });

  it.each([
    // Fora do catálogo, e no catálogo sem o papel de decisão.
    [{ AWIKA_JUIZ_MOTOR: 'gemini-cli' }, ['AWIKA_JUIZ_MOTOR']],
    [{ AWIKA_JUIZ_MOTOR: 'antigravity' }, ['AWIKA_JUIZ_MOTOR']],
    [{ AWIKA_JUIZ_MOTOR: '' }, ['AWIKA_JUIZ_MOTOR']],
    // Um esforço que o motor do juiz não tem.
    [{ AWIKA_JUIZ_ESFORCO: 'altissimo' }, ['AWIKA_JUIZ_ESFORCO']],
    // Um modelo que viraria opção de linha de comando.
    [{ AWIKA_JUIZ_MODELO: '--dangerously-skip-permissions' }, ['AWIKA_JUIZ_MODELO']],
    [{ AWIKA_JUIZ_MODELO: 'opus --x' }, ['AWIKA_JUIZ_MODELO']],
  ])('recusa o juiz configurado como %j', (origem, campos) => {
    try {
      lerEnv(origem);
      expect.unreachable('devia ter recusado');
    } catch (erro) {
      expect((erro as EnvInvalida).campos).toEqual(campos);
    }
  });

  it('diz o nome da variável recusada sem repetir o valor', () => {
    try {
      lerEnv({ AWIKA_PORTA: 'valor-secreto', NODE_ENV: 'outro-secreto' });
      expect.unreachable('devia ter recusado');
    } catch (erro) {
      expect(erro).toBeInstanceOf(EnvInvalida);
      const invalida = erro as EnvInvalida;
      expect([...invalida.campos].sort()).toEqual(['AWIKA_PORTA', 'NODE_ENV']);
      expect(invalida.message).not.toContain('secreto');
    }
  });
});

describe('ambienteDoMotor', () => {
  it('passa o que o motor precisa e segura a configuração e os segredos do servidor', () => {
    const origem = {
      PATH: '/usr/bin',
      HOME: '/data',
      CLAUDE_CONFIG_DIR: '/data/claude',
      DISABLE_AUTOUPDATER: '1',
      ANTHROPIC_API_KEY: 'chave-do-motor',
      LC_ALL: 'pt_BR.UTF-8',
      HTTPS_PROXY: 'http://proxy:3128',
      Path: 'C:\\Windows',
      AWIKA_DADOS: '/data',
      AWIKA_PORTA_GANCHO: '8791',
      AWIKA_JUIZ_MOTOR: 'codex',
      AWIKA_JUIZ_MODELO: 'gpt-6.2-sol',
      AWIKA_JUIZ_ESFORCO: 'high',
      AWIKA_TURNO_TOKEN: 'de-outro-turno',
      AWIKA_GOOGLE_MCP: '1',
      AWIKA_GOOGLE_CLIENT_ID: 'cliente-oauth-google',
      AWIKA_GOOGLE_CLIENT_SECRET: 'segredo-oauth-google',
      EXPO_ACCESS_TOKEN: 'segredo-de-push',
      DATABASE_URL: 'segredo',
      NODE_OPTIONS: '--require ./x.js',
      VAZIA: undefined,
    };
    expect(ambienteDoMotor(origem)).toEqual({
      PATH: '/usr/bin',
      HOME: '/data',
      CLAUDE_CONFIG_DIR: '/data/claude',
      DISABLE_AUTOUPDATER: '1',
      ANTHROPIC_API_KEY: 'chave-do-motor',
      LC_ALL: 'pt_BR.UTF-8',
      HTTPS_PROXY: 'http://proxy:3128',
      Path: 'C:\\Windows',
    });
  });

  it('dá a cada motor só as variáveis dele', () => {
    const origem = {
      PATH: '/usr/bin',
      CLAUDE_CONFIG_DIR: '/data/claude',
      ANTHROPIC_API_KEY: 'chave-do-claude',
      CODEX_HOME: '/data/codex',
      OPENAI_API_KEY: 'chave-do-codex',
      GEMINI_API_KEY: 'chave-do-gemini',
      GOOGLE_CLOUD_PROJECT: 'projeto',
      AGY_CLI_DISABLE_AUTO_UPDATE: '1',
      AWIKA_CODEX_BIN: 'codex',
      AWIKA_AGY_BIN: 'agy',
      AWIKA_GOOGLE_CLIENT_ID: 'cliente-oauth',
      AWIKA_GOOGLE_CLIENT_SECRET: 'segredo-oauth',
    };
    expect(ambienteDoMotor(origem, 'claude-code')).toEqual({ PATH: '/usr/bin', CLAUDE_CONFIG_DIR: '/data/claude', ANTHROPIC_API_KEY: 'chave-do-claude' });
    expect(ambienteDoMotor(origem, 'codex')).toEqual({ PATH: '/usr/bin', CODEX_HOME: '/data/codex', OPENAI_API_KEY: 'chave-do-codex' });
    expect(ambienteDoMotor(origem, 'antigravity')).toEqual({
      PATH: '/usr/bin',
      GEMINI_API_KEY: 'chave-do-gemini',
      GOOGLE_CLOUD_PROJECT: 'projeto',
      AGY_CLI_DISABLE_AUTO_UPDATE: '1',
    });
  });
});

describe('lerPastaDoBot', () => {
  it('só aceita um caminho completo', () => {
    const completo = path.resolve('/data/trabalho/bot');
    expect(lerPastaDoBot({ AWIKA_PASTA_DO_BOT: completo })).toBe(completo);
    for (const valor of [undefined, '', 'trabalho/bot', '../bot']) expect(lerPastaDoBot({ AWIKA_PASTA_DO_BOT: valor })).toBeNull();
  });
});

describe('lerGoogleMcpAtivo', () => {
  it('só habilita com AWIKA_GOOGLE_MCP=1', () => {
    expect(lerGoogleMcpAtivo({ AWIKA_GOOGLE_MCP: '1' })).toBe(true);
    for (const valor of [undefined, '', '0', 'true', 'sim', ' 1 ']) {
      expect(lerGoogleMcpAtivo({ AWIKA_GOOGLE_MCP: valor })).toBe(false);
    }
  });
});

describe('lerEnvDoGancho', () => {
  it('lê a porta e o token do turno', () => {
    expect(lerEnvDoGancho({ AWIKA_PORTA_GANCHO: '8791', AWIKA_TURNO_TOKEN: 'abc' })).toEqual({ porta: 8791, token: 'abc' });
  });

  it.each([
    ['sem nada', {}],
    ['sem token', { AWIKA_PORTA_GANCHO: '8791' }],
    ['token vazio', { AWIKA_PORTA_GANCHO: '8791', AWIKA_TURNO_TOKEN: '' }],
    ['porta que não é número', { AWIKA_PORTA_GANCHO: 'abc', AWIKA_TURNO_TOKEN: 'abc' }],
    ['porta fora da faixa', { AWIKA_PORTA_GANCHO: '70000', AWIKA_TURNO_TOKEN: 'abc' }],
  ])('devolve nulo %s', (_caso, origem) => {
    expect(lerEnvDoGancho(origem)).toBeNull();
  });
});
