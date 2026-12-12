import { describe, expect, it, vi } from 'vitest';
import { criarRecarga } from './recarga';
import { botDoAviso, desligarAvisoNoAparelho, destinoDoAviso, prepararAviso, type Permissao, type RecursosDoAviso } from './aviso-push';

const ENDERECO = 'ExponentPushToken[aaaaaaaaaaaaaaaaaaaaaa]';

function recursos(extra: Partial<RecursosDoAviso> & { inicial?: Permissao; resposta?: Permissao } = {}) {
  const { inicial = 'granted', resposta = 'granted', ...resto } = extra;
  const ordem: string[] = [];
  const montados: RecursosDoAviso = {
    projetoExpo: 'projeto-de-teste',
    ehAparelho: true,
    preparar: vi.fn(async () => {
      ordem.push('preparar');
    }),
    permissao: vi.fn(async () => {
      ordem.push('permissao');
      return inicial;
    }),
    pedirPermissao: vi.fn(async () => {
      ordem.push('pedirPermissao');
      return resposta;
    }),
    obterEndereco: vi.fn(async () => {
      ordem.push('obterEndereco');
      return ENDERECO;
    }),
    registrar: vi.fn(async () => {
      ordem.push('registrar');
    }),
    esquecer: vi.fn(async () => {
      ordem.push('esquecer');
    }),
    ...resto,
  };
  return { montados, ordem };
}

describe('prepararAviso', () => {
  it('reconfere a permissão após o registro em curso e termina sem endereço quando ela foi negada', async () => {
    let permissao: Permissao = 'granted';
    const endereco = Promise.withResolvers<string>();
    const { montados, ordem } = recursos({ permissao: async () => permissao, obterEndereco: vi.fn(() => endereco.promise) });
    const recarga = criarRecarga({ serializar: true, carregar: async () => { await prepararAviso(montados); } });
    recarga.pedir();
    await vi.waitFor(() => expect(montados.obterEndereco).toHaveBeenCalledOnce());
    permissao = 'denied';
    const ultima = recarga.pedir();
    await Promise.resolve();
    await Promise.resolve();
    endereco.resolve(ENDERECO);
    await ultima;
    await vi.waitFor(() => expect(montados.registrar).toHaveBeenCalledOnce());
    expect(ordem.filter((item) => item === 'registrar' || item === 'esquecer')).toEqual(['registrar', 'esquecer']);
    recarga.parar();
  });

  it('com permissão, pega o endereço com o projeto do app e o entrega ao servidor', async () => {
    const { montados, ordem } = recursos();
    await expect(prepararAviso(montados)).resolves.toBe('registrado');
    expect(ordem).toEqual(['preparar', 'permissao', 'obterEndereco', 'registrar']);
    expect(montados.obterEndereco).toHaveBeenCalledWith('projeto-de-teste');
    expect(montados.registrar).toHaveBeenCalledWith(ENDERECO);
  });

  it('pergunta a quem ainda não respondeu, e registra se a pessoa deixar', async () => {
    const { montados, ordem } = recursos({ inicial: 'undetermined', resposta: 'granted' });
    await expect(prepararAviso(montados)).resolves.toBe('registrado');
    expect(ordem).toEqual(['preparar', 'permissao', 'pedirPermissao', 'obterEndereco', 'registrar']);
  });

  it.each([
    ['a pessoa diz não na pergunta', 'undetermined', 'denied', ['preparar', 'permissao', 'pedirPermissao', 'esquecer']],
    ['a pessoa já tinha dito não: não pergunta de novo', 'denied', 'granted', ['preparar', 'permissao', 'esquecer']],
  ] as const)('%s, e o servidor esquece o endereço que o aparelho tenha deixado', async (_caso, inicial, resposta, esperado) => {
    const { montados, ordem } = recursos({ inicial, resposta });
    await expect(prepararAviso(montados)).resolves.toBe('sem_permissao');
    expect(ordem).toEqual(esperado);
    expect(montados.registrar).not.toHaveBeenCalled();
  });

  it('sem permissão, se o servidor não esquece o endereço, diz que isso ficou pendente', async () => {
    const { montados } = recursos({ inicial: 'denied', esquecer: async () => Promise.reject(new Error('sem rede')) });
    await expect(prepararAviso(montados)).resolves.toBe('esquecer_pendente');
    expect(montados.registrar).not.toHaveBeenCalled();
  });

  it('app sem projeto na conta Expo não pede nada nem fala com o servidor', async () => {
    const { montados, ordem } = recursos({ projetoExpo: null });
    await expect(prepararAviso(montados)).resolves.toBe('sem_projeto');
    expect(ordem).toEqual([]);
  });

  it('simulador não pede nada nem fala com o servidor', async () => {
    const { montados, ordem } = recursos({ ehAparelho: false });
    await expect(prepararAviso(montados)).resolves.toBe('sem_aparelho');
    expect(ordem).toEqual([]);
  });

  it.each([
    ['o serviço de push não dá o endereço', { obterEndereco: async () => Promise.reject(new Error('sem rede')) }],
    ['o servidor não guarda o endereço', { registrar: async () => Promise.reject(new Error('sem rede')) }],
    ['a permissão não pode ser lida', { permissao: async () => Promise.reject(new Error('módulo ausente')) }],
  ])('%s: não rejeita, e diz que falhou', async (_caso, extra) => {
    const { montados } = recursos(extra);
    await expect(prepararAviso(montados)).resolves.toBe('falhou');
  });

  it('endereço fora do formato não vai ao servidor', async () => {
    const { montados } = recursos({ obterEndereco: async () => 'https://outro.lugar/qualquer-coisa' });
    await expect(prepararAviso(montados)).resolves.toBe('falhou');
    expect(montados.registrar).not.toHaveBeenCalled();
  });
});

describe('desligarAvisoNoAparelho', () => {
  it('desliga o aviso no aparelho, sem passar pelo servidor', async () => {
    const desligar = vi.fn(async () => {});
    await expect(desligarAvisoNoAparelho({ projetoExpo: 'projeto-de-teste', ehAparelho: true, desligar })).resolves.toBe('desligado');
    expect(desligar).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['sem projeto na conta Expo', { projetoExpo: null, ehAparelho: true }, 'sem_projeto'],
    ['num simulador', { projetoExpo: 'projeto-de-teste', ehAparelho: false }, 'sem_aparelho'],
  ] as const)('%s, não há o que desligar', async (_caso, ambiente, esperado) => {
    const desligar = vi.fn(async () => {});
    await expect(desligarAvisoNoAparelho({ ...ambiente, desligar })).resolves.toBe(esperado);
    expect(desligar).not.toHaveBeenCalled();
  });

  it('quando o sistema recusa, diz que falhou e não rejeita', async () => {
    const desligar = vi.fn(async () => {
      throw new Error('indisponível');
    });
    await expect(desligarAvisoNoAparelho({ projetoExpo: 'projeto-de-teste', ehAparelho: true, desligar })).resolves.toBe('falhou');
  });
});

describe('botDoAviso', () => {
  it('lê o bot que o servidor mandou no aviso', () => {
    expect(botDoAviso({ botId: 'abcdefgh12345678' })).toBe('abcdefgh12345678');
  });

  it.each([
    ['sem dados', undefined],
    ['dados que não são objeto', 'abcdefgh12345678'],
    ['sem o bot', { outro: 1 }],
    ['um bot fora do formato', { botId: '../parear' }],
    ['um bot que não é texto', { botId: 12345678 }],
  ])('%s: não abre conversa nenhuma', (_caso, dados) => {
    expect(botDoAviso(dados)).toBeNull();
  });
});

describe('destinoDoAviso', () => {
  const BOT = 'abcdefgh12345678';

  it('abre a conversa do bot que a sessão atual conhece', () => {
    expect(destinoDoAviso({ botId: BOT }, ['outroboto0000001', BOT])).toEqual({ tipo: 'abrir', botId: BOT });
  });

  it('o aviso de uma tarefa que espera a revisão traz também a tarefa, e abre a lista "Precisa de você": o celular não tem tela de tarefa', () => {
    expect(destinoDoAviso({ botId: BOT, tarefaId: 'tarefa0000000001' }, [BOT])).toEqual({ tipo: 'pendencias' });
    expect(destinoDoAviso({ botId: BOT, tarefaId: 'tarefa0000000001' }, [])).toEqual({ tipo: 'indisponivel' });
    expect(destinoDoAviso({ tarefaId: 'tarefa0000000001' }, [BOT])).toEqual({ tipo: 'ignorar' });
    // Uma tarefa fora do formato não vale: fica o aviso de pedido, que abre a conversa.
    expect(destinoDoAviso({ botId: BOT, tarefaId: '../quadro' }, [BOT])).toEqual({ tipo: 'abrir', botId: BOT });
  });

  it('o aviso de um bot que a sessão atual não conhece, como o de outro servidor, não abre nada e avisa', () => {
    expect(destinoDoAviso({ botId: BOT }, ['outroboto0000001'])).toEqual({ tipo: 'indisponivel' });
    expect(destinoDoAviso({ botId: BOT }, [])).toEqual({ tipo: 'indisponivel' });
  });

  it('o que não é aviso do awikabot é ignorado', () => {
    expect(destinoDoAviso({ botId: '../parear' }, [BOT])).toEqual({ tipo: 'ignorar' });
    expect(destinoDoAviso(undefined, [BOT])).toEqual({ tipo: 'ignorar' });
  });
});
