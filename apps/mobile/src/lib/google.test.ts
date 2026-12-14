import { describe, expect, it } from 'vitest';
import type { IntegracaoGoogle } from '@awikabot/core';
import { ErroApi } from './erros';
import {
  alternarSelecaoServico,
  descreverErroGoogle,
  ehServidorSemGoogle,
  escoposPrevistos,
  normalizarPermissoesDoBot,
  permissoesVaziasDoBot,
  resumoDosServicosDoBot,
  rotuloDoServicoNaConta,
  selecaoInicialOAuth,
  servicosAtivosDasPermissoes,
} from './google';

const INTEGRACAO_PARCIAL: IntegracaoGoogle = {
  conectada: true,
  oauthConfigurado: true,
  versaoConexao: 2,
  contaRotulo: 'conta@exemplo.test',
  conectadaEm: 1_700_000_000_000,
  servicosConectados: 2,
  servicos: [
    {
      servico: 'gmail',
      nome: 'Gmail',
      leituraConcedida: true,
      escritaConcedida: true,
      escopoLeitura: 'https://www.googleapis.com/auth/gmail.readonly',
      escopoEscrita: 'https://www.googleapis.com/auth/gmail.send',
      descricaoLeitura: 'Ler mensagens do Gmail',
      descricaoEscrita: 'Enviar e-mails pelo Gmail',
    },
    {
      servico: 'calendar',
      nome: 'Google Agenda',
      leituraConcedida: true,
      escritaConcedida: false,
      escopoLeitura: 'https://www.googleapis.com/auth/calendar.readonly',
      escopoEscrita: 'https://www.googleapis.com/auth/calendar.events',
      descricaoLeitura: 'Ler eventos da Agenda',
      descricaoEscrita: 'Criar e editar eventos da Agenda',
    },
    {
      servico: 'drive',
      nome: 'Google Drive',
      leituraConcedida: false,
      escritaConcedida: false,
      escopoLeitura: 'https://www.googleapis.com/auth/drive.readonly',
      escopoEscrita: 'https://www.googleapis.com/auth/drive.file',
      descricaoLeitura: 'Listar arquivos do Drive',
      descricaoEscrita: 'Compartilhar arquivos do Drive',
    },
    {
      servico: 'docs',
      nome: 'Google Docs',
      leituraConcedida: false,
      escritaConcedida: false,
      escopoLeitura: 'https://www.googleapis.com/auth/documents.readonly',
      escopoEscrita: 'https://www.googleapis.com/auth/documents',
      descricaoLeitura: 'Ler documentos do Docs',
      descricaoEscrita: 'Editar documentos do Docs',
    },
    {
      servico: 'slides',
      nome: 'Google Slides',
      leituraConcedida: false,
      escritaConcedida: false,
      escopoLeitura: 'https://www.googleapis.com/auth/presentations.readonly',
      escopoEscrita: 'https://www.googleapis.com/auth/presentations',
      descricaoLeitura: 'Ler apresentações do Slides',
      descricaoEscrita: 'Editar apresentações do Slides',
    },
    {
      servico: 'sheets',
      nome: 'Google Sheets',
      leituraConcedida: false,
      escritaConcedida: false,
      escopoLeitura: 'https://www.googleapis.com/auth/spreadsheets.readonly',
      escopoEscrita: 'https://www.googleapis.com/auth/spreadsheets',
      descricaoLeitura: 'Ler planilhas do Sheets',
      descricaoEscrita: 'Editar planilhas do Sheets',
    },
  ],
};

describe('integração Google no celular (helpers puros)', () => {
  it('descreve cada serviço da conta e resume os serviços ativos de um bot na ordem fixa', () => {
    expect(rotuloDoServicoNaConta(INTEGRACAO_PARCIAL.servicos[0])).toBe('Leitura e escrita');
    expect(rotuloDoServicoNaConta(INTEGRACAO_PARCIAL.servicos[1])).toBe('Leitura');
    expect(rotuloDoServicoNaConta(INTEGRACAO_PARCIAL.servicos[2])).toBe('Não conectado');

    expect(resumoDosServicosDoBot(undefined)).toBeNull();
    expect(resumoDosServicosDoBot([])).toBeNull();
    expect(resumoDosServicosDoBot(['sheets', 'gmail', 'calendar'])).toBe('Google: Gmail, Agenda, Sheets');
  });

  it('monta a prévia exata dos escopos OAuth antes do consentimento', () => {
    const inicial = selecaoInicialOAuth(INTEGRACAO_PARCIAL);
    const previaInicial = escoposPrevistos(INTEGRACAO_PARCIAL, inicial);
    expect(previaInicial.map((p) => p.escopo)).toEqual([
      'https://www.googleapis.com/auth/gmail.readonly',
      'https://www.googleapis.com/auth/gmail.send',
      'https://www.googleapis.com/auth/calendar.readonly',
    ]);

    const comDrive = alternarSelecaoServico(inicial, 'drive', 'leitura');
    const previaComDrive = escoposPrevistos(INTEGRACAO_PARCIAL, comDrive);
    expect(previaComDrive.map((p) => p.servico)).toEqual(['gmail', 'gmail', 'calendar', 'drive']);
  });

  it('normaliza permissões por bot começando tudo desligado e extrai serviços ativos', () => {
    const vazias = permissoesVaziasDoBot();
    expect(vazias).toHaveLength(6);
    expect(servicosAtivosDasPermissoes(vazias)).toEqual([]);

    const norm = normalizarPermissoesDoBot([{ servico: 'docs', leitura: false, escrita: true }]);
    expect(norm).toHaveLength(6);
    expect(servicosAtivosDasPermissoes(norm)).toEqual(['docs']);
  });

  it('distingue servidor anterior (404 nao_encontrado) e traduz erros específicos do Google', () => {
    expect(ehServidorSemGoogle(new ErroApi('nao_encontrado', 404))).toBe(true);
    expect(ehServidorSemGoogle(new ErroApi('erro_interno', 500))).toBe(false);
    expect(descreverErroGoogle(new ErroApi('oauth_nao_configurado', 409))).toContain('AWIKA_GOOGLE_CLIENT_ID');
    expect(descreverErroGoogle(new ErroApi('estado_oauth_invalido', 400))).toContain('expirou');
  });
});
