//! Operações da integração com serviços do Google. Nenhum token do Google entra ou sai destas rotas
//! (apenas o código OAuth de uso único na conclusão, cujo `Debug` esconde o valor).

use super::{Api, Credencial, ErroApi, caminho_com_id, ler, portador};
use crate::contrato::{
    AprovacaoGoogle, AtualizarPermissoesGoogleDoBot, ConclusaoOAuthGoogle, DecisaoAprovacao, DesconexaoGoogle, InicioOAuthGoogle,
    IntegracaoGoogle, ListaAprovacoesGoogle, OperacaoGoogle, PermissoesGoogleDoBot, RespostaInicioOAuthGoogle, ResultadoOperacaoGoogle,
};

impl Api {
    /// `GET /v1/integracoes/google`: estado da conexão, quantos serviços estão conectados e os
    /// escopos de leitura e escrita de cada um dos seis serviços.
    pub fn integracao_google(&self, credencial: &Credencial) -> Result<IntegracaoGoogle, ErroApi> {
        self.obter(credencial, "/v1/integracoes/google")
    }

    /// `POST /v1/integracoes/google/oauth/iniciar`: gera URL OAuth PKCE S256 e `state` de uso único.
    pub fn iniciar_oauth_google(&self, credencial: &Credencial, pedido: &InicioOAuthGoogle) -> Result<RespostaInicioOAuthGoogle, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), "/v1/integracoes/google/oauth/iniciar", pedido)
    }

    /// `POST /v1/integracoes/google/oauth/concluir`: conclui a troca do código OAuth no servidor.
    pub fn concluir_oauth_google(&self, credencial: &Credencial, pedido: &ConclusaoOAuthGoogle) -> Result<IntegracaoGoogle, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), "/v1/integracoes/google/oauth/concluir", pedido)
    }

    /// `DELETE /v1/integracoes/google`: desconecta localmente na hora e tenta revogar no Google.
    pub fn desconectar_google(&self, credencial: &Credencial) -> Result<DesconexaoGoogle, ErroApi> {
        let url = format!("{}/v1/integracoes/google", credencial.servidor);
        ler(self.agente.delete(url).header("accept", "application/json").header("authorization", portador(credencial)).call())
    }

    /// `GET /v1/integracoes/google/aprovacoes`: ações externas Google aguardando aprovação da pessoa.
    pub fn listar_aprovacoes_google(&self, credencial: &Credencial) -> Result<ListaAprovacoesGoogle, ErroApi> {
        self.obter(credencial, "/v1/integracoes/google/aprovacoes")
    }

    /// `POST /v1/integracoes/google/aprovacoes/:id`: aprova ou nega uma ação externa Google.
    pub fn decidir_aprovacao_google(
        &self,
        credencial: &Credencial,
        aprovacao_id: &str,
        decisao: &DecisaoAprovacao,
    ) -> Result<AprovacaoGoogle, ErroApi> {
        let caminho = caminho_com_id("/v1/integracoes/google/aprovacoes/", aprovacao_id, "")?;
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho, decisao)
    }

    /// `GET /v1/bots/:id/integracoes/google`: permissões de leitura e escrita por serviço do bot.
    pub fn permissoes_google_do_bot(&self, credencial: &Credencial, bot_id: &str) -> Result<PermissoesGoogleDoBot, ErroApi> {
        let caminho = caminho_com_id("/v1/bots/", bot_id, "/integracoes/google")?;
        self.obter(credencial, &caminho)
    }

    /// `PUT /v1/bots/:id/integracoes/google`: atualiza leitura e escrita separadamente por serviço.
    pub fn atualizar_permissoes_google_do_bot(
        &self,
        credencial: &Credencial,
        bot_id: &str,
        pedido: &AtualizarPermissoesGoogleDoBot,
    ) -> Result<PermissoesGoogleDoBot, ErroApi> {
        let caminho = caminho_com_id("/v1/bots/", bot_id, "/integracoes/google")?;
        let url = format!("{}{caminho}", credencial.servidor);
        ler(self.agente.put(url).header("accept", "application/json").header("authorization", portador(credencial)).send_json(pedido))
    }

    /// `POST /v1/bots/:id/integracoes/google/executar`: dispara operação tipada no conector isolado.
    pub fn executar_operacao_google(
        &self,
        credencial: &Credencial,
        bot_id: &str,
        pedido: &OperacaoGoogle,
    ) -> Result<ResultadoOperacaoGoogle, ErroApi> {
        let caminho = caminho_com_id("/v1/bots/", bot_id, "/integracoes/google/executar")?;
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho, pedido)
    }
}

#[cfg(test)]
mod testes {
    use std::time::Duration;

    use super::*;
    use crate::contrato::{DecisaoAprovacaoDecisao, OperacaoGoogleModo, ServicoGoogle, SolicitacaoServicoGoogle};

    #[test]
    fn so_ids_do_servidor_entram_nas_rotas_google() {
        let credencial = Credencial { servidor: "http://127.0.0.1:9".into(), token: "t".repeat(43) };
        let api = Api::com_prazo(Duration::from_millis(1));
        let ruim = "../dispositivo";
        let atualizar = AtualizarPermissoesGoogleDoBot {
            permissoes: vec![SolicitacaoServicoGoogle { servico: ServicoGoogle::Calendar, leitura: true, escrita: false }],
        };
        let operacao = OperacaoGoogle {
            servico: ServicoGoogle::Calendar,
            modo: OperacaoGoogleModo::Leitura,
            operacao: "listar_eventos".into(),
            destino: "primary".into(),
            resumo_acao: None,
            aprovacao_id: None,
            parametros: None,
        };
        assert_eq!(api.permissoes_google_do_bot(&credencial, ruim).err(), Some(ErroApi::IdInvalido));
        assert_eq!(api.atualizar_permissoes_google_do_bot(&credencial, ruim, &atualizar).err(), Some(ErroApi::IdInvalido));
        assert_eq!(api.executar_operacao_google(&credencial, ruim, &operacao).err(), Some(ErroApi::IdInvalido));
        assert_eq!(
            api.decidir_aprovacao_google(&credencial, ruim, &DecisaoAprovacao { decisao: DecisaoAprovacaoDecisao::Aprovar }).err(),
            Some(ErroApi::IdInvalido)
        );
    }
}
