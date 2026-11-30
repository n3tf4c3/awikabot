/**
 * Os avisos de um formulário depois de uma mudança: dos avisos da última tentativa de enviar
 * (`daTentativa`), ficam só os dos campos que a validação de agora (`deAgora`) ainda aponta, com a
 * frase de agora. O aviso de um campo que voltou a valer sai na hora e volta se ele errar de novo;
 * um campo que só ficou errado depois da tentativa não ganha aviso enquanto a pessoa digita.
 */
export function avisosQueSeguem<Campo extends string>(
  daTentativa: Partial<Record<Campo, string>>,
  deAgora: Partial<Record<Campo, string>>,
): Partial<Record<Campo, string>> {
  const seguem: Partial<Record<Campo, string>> = {};
  for (const campo of Object.keys(daTentativa) as Campo[]) {
    const aviso = deAgora[campo];
    if (aviso !== undefined) seguem[campo] = aviso;
  }
  return seguem;
}
