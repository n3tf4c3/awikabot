/** Regras optativas do SKILL.md. Uma linha por uso, sem executar expressões da pessoa. */
export type UsoDaSkill = 'canal' | 'tarefa' | 'conversa';
export type FormatoDaSkill = { prefixo: string } | { opcoes: string[] };

export function lerSkill(skill: string) {
  const formatos: Partial<Record<UsoDaSkill, FormatoDaSkill>> = {};
  const linhas: string[] = [];
  for (const linha of skill.split(/\r\n?|\n/)) {
    const texto = linha.trim();
    if (!/^@sa[ií]da\b/i.test(texto)) {
      linhas.push(linha);
      continue;
    }
    const [marca, uso, regra, sobra] = texto.split(/[ \t]+/);
    if (marca !== '@saida' || (uso !== 'canal' && uso !== 'tarefa' && uso !== 'conversa')
      || !regra || sobra || formatos[uso]) return null;
    const inteiro = /^([A-Za-z0-9_-]{0,48})\{inteiro\}$/.exec(regra);
    if (inteiro) {
      formatos[uso] = { prefixo: inteiro[1]! };
    } else {
      const opcoes = regra.split('|');
      if (opcoes.length > 12 || new Set(opcoes).size !== opcoes.length || opcoes.some((o) => !/^[A-Za-z0-9_-]{1,48}$/.test(o))) return null;
      formatos[uso] = { opcoes };
    }
  }
  return { instrucoes: linhas.join('\n'), formatos };
}

export function confereSaida(formato: FormatoDaSkill, saida: string): boolean {
  const texto = saida.trim();
  if ('opcoes' in formato) return formato.opcoes.includes(texto);
  return texto.startsWith(formato.prefixo) && /^-?[0-9]+$/.test(texto.slice(formato.prefixo.length));
}
