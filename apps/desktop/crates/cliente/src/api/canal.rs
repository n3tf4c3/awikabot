//! Operações do canal, sempre no ambiente escolhido. Só o id validado entra no caminho.

use super::{Api, Credencial, ErroApi, caminho_com_id, ler, portador};
use crate::contrato::{
    Biblioteca, Canal, ConfiguracaoDoCanal, ConsultaAoLider, Delegacao, EnvioAoCanal, NovoFluxoDoCanal, ParadaDoCanal, PerfilProfissional,
    RepasseDoCanal, SugestaoDoCanal,
};
use std::time::Duration;

fn caminho(ambiente: &str, operacao: &str) -> Result<String, ErroApi> {
    caminho_com_id("/v1/ambientes/", ambiente, &format!("/canal{operacao}"))
}

impl Api {
    pub fn profissoes(&self, credencial: &Credencial) -> Result<Biblioteca, ErroApi> {
        self.obter(credencial, "/v1/profissoes")
    }

    pub fn perfil(&self, credencial: &Credencial, bot: &str) -> Result<PerfilProfissional, ErroApi> {
        self.obter(credencial, &caminho_com_id("/v1/bots/", bot, "/perfil")?)
    }

    pub fn distribuir(&self, credencial: &Credencial, ambiente: &str, delegacao: &Delegacao) -> Result<SugestaoDoCanal, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho(ambiente, "/distribuir")?, delegacao)
    }

    pub fn canal(&self, credencial: &Credencial, ambiente: &str) -> Result<Canal, ErroApi> {
        self.obter(credencial, &caminho(ambiente, "")?)
    }

    pub fn configurar_canal(&self, credencial: &Credencial, ambiente: &str, equipe: &ConfiguracaoDoCanal) -> Result<Canal, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho(ambiente, "")?, equipe)
    }

    pub fn enviar_ao_canal(&self, credencial: &Credencial, ambiente: &str, envio: &EnvioAoCanal) -> Result<Canal, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho(ambiente, "/pedidos")?, envio)
    }

    pub fn repassar_no_canal(&self, credencial: &Credencial, ambiente: &str, repasse: &RepasseDoCanal) -> Result<Canal, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho(ambiente, "/repassar")?, repasse)
    }

    pub fn salvar_fluxo_do_canal(&self, credencial: &Credencial, ambiente: &str, fluxo: &NovoFluxoDoCanal) -> Result<Canal, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho(ambiente, "/fluxos")?, fluxo)
    }

    pub fn parar_no_canal(&self, credencial: &Credencial, ambiente: &str, parada: &ParadaDoCanal) -> Result<Canal, ErroApi> {
        self.enviar(&credencial.servidor, Some(&credencial.token), &caminho(ambiente, "/parar")?, parada)
    }

    /// O líder pode levar até 20 segundos para sugerir a ordem. A sugestão não cria tarefas.
    pub fn consultar_lider(&self, credencial: &Credencial, ambiente: &str, consulta: &ConsultaAoLider) -> Result<SugestaoDoCanal, ErroApi> {
        let url = format!("{}{}", credencial.servidor, caminho(ambiente, "/sugerir")?);
        let pedido = self.agente.post(url).config().timeout_global(Some(Duration::from_secs(30))).build();
        ler(pedido.header("accept", "application/json").header("authorization", portador(credencial)).send_json(consulta))
    }
}
