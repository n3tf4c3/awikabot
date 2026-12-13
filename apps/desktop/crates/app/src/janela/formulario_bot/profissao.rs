//! Editor dos documentos privados. Só o formulário da mesma abertura recebe os dados.
use super::{CampoDeTexto, ErroApi, Formulario, Janela, Opcao, Tela, botao, campo_do_formulario, rotulo_do_campo, tema, texto_pequeno};
use awikabot_cliente::contrato::{Biblioteca, PerfilProfissional, Profissao, limites};
use awikabot_cliente::profissao::ler_markdown;
use gpui::{Context, Entity, PathPromptOptions, div, prelude::*};

pub(super) struct Editor {
    lista: Vec<Profissao>,
    original: Option<PerfilProfissional>,
    funcao: String,
    proxima: String,
    titulo: Entity<CampoDeTexto>,
    skill: Entity<CampoDeTexto>,
    memoria: Entity<CampoDeTexto>,
    carregando: bool,
}

impl Formulario {
    #[cfg(test)]
    pub(in crate::janela) fn profissoes_prontas(&self) -> bool {
        !self.profissao.lista.is_empty()
    }

    pub(in crate::janela) fn campos(&self) -> Vec<&Entity<CampoDeTexto>> {
        let mut campos = vec![&self.nome];
        let p = &self.profissao;
        if !p.funcao.is_empty() {
            campos.extend([&p.titulo, &p.skill, &p.memoria]);
        }
        campos.extend([&self.modelo, &self.instrucoes]);
        campos
    }
}

impl Editor {
    pub(super) fn novo(cx: &mut Context<Janela>) -> Self {
        Self {
            lista: Vec::new(),
            original: None,
            funcao: String::new(),
            proxima: String::new(),
            carregando: true,
            titulo: cx.new(|cx| CampoDeTexto::new("Nome da especialidade", limites::NOME_PROFISSAO, cx)),
            skill: cx.new(|cx| CampoDeTexto::area("Instruções da profissão", limites::SKILL, (3, 9), false, cx)),
            memoria: cx.new(|cx| CampoDeTexto::area("Preferências e decisões. Uma por linha.", limites::MEMORIA_BOT, (3, 9), false, cx)),
        }
    }

    pub(super) fn alteracao(&self, cx: &Context<Janela>) -> Result<Option<PerfilProfissional>, &'static str> {
        if self.funcao.is_empty() {
            return Ok(None);
        }
        let p = PerfilProfissional {
            funcao: self.funcao.clone(),
            titulo: self.titulo.read(cx).texto().trim().to_owned(),
            skill: self.skill.read(cx).texto().trim().to_owned(),
            memoria: self.memoria.read(cx).texto().to_owned(),
            proxima: self.proxima.clone(),
            versao: self.original.as_ref().map_or(0, |o| o.versao),
        };
        if p.titulo.is_empty() || p.skill.is_empty() {
            return Err("Preencha a profissão e o conteúdo de SKILL.md.");
        }
        Ok((self.original.as_ref() != Some(&p)).then_some(p))
    }
}

impl Janela {
    pub(super) fn carregar_profissoes(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &self.tela else { return };
        let Some(f) = &s.formulario else { return };
        let chave = f.nome.entity_id();
        let id = f.bot.as_ref().filter(|b| b.especialidade.is_some()).map(|b| b.id.clone());
        let cred = s.credencial.clone();
        let volta = cred.clone();
        self.em_segundo_plano(
            cx,
            move |api| {
                let lista = api.profissoes(&cred)?;
                let perfil = id.map(|id| api.perfil(&cred, &id)).transpose()?;
                Ok((lista, perfil))
            },
            move |j, r: Result<(Biblioteca, Option<PerfilProfissional>), ErroApi>, cx| {
                if matches!(r, Err(ErroApi::NaoAutenticado)) {
                    j.conferir::<()>(&volta, Err(ErroApi::NaoAutenticado), cx);
                    return;
                }
                let Some(f) = j.sessao_de(&volta).and_then(|s| s.formulario.as_mut()).filter(|f| f.nome.entity_id() == chave) else {
                    return;
                };
                let p = &mut f.profissao;
                p.carregando = false;
                if let Ok((lista, perfil)) = r {
                    p.lista = lista.profissoes;
                    if let Some(o) = perfil {
                        p.funcao = o.funcao.clone();
                        p.proxima = o.proxima.clone();
                        p.titulo.update(cx, |c, cx| c.definir(&o.titulo, cx));
                        p.skill.update(cx, |c, cx| c.definir(&o.skill, cx));
                        p.memoria.update(cx, |c, cx| c.definir(&o.memoria, cx));
                        p.original = Some(o);
                    }
                }
                cx.notify();
            },
        );
    }

    fn selecionar_profissao(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        let Some(f) = &mut s.formulario else { return };
        let p = &mut f.profissao;
        if p.funcao == valor || f.ocupado {
            return;
        }
        let anterior = p.lista.iter().find(|o| o.funcao == p.funcao);
        if let Some(o) = p.lista.iter().find(|o| o.funcao == valor) {
            // Uma troca de base preserva um texto personalizado ou importado.
            if p.titulo.read(cx).texto().is_empty() || anterior.is_some_and(|a| a.titulo == p.titulo.read(cx).texto()) {
                p.titulo.update(cx, |c, cx| c.definir(&o.titulo, cx));
            }
            if p.skill.read(cx).texto().is_empty() || anterior.is_some_and(|a| a.skill == p.skill.read(cx).texto()) {
                p.skill.update(cx, |c, cx| c.definir(&o.skill, cx));
            }
        } else if !valor.is_empty() || p.original.is_some() {
            return;
        }
        p.funcao = valor.into();
        p.proxima.clear();
        cx.notify();
    }

    fn escolher_delegacao(&mut self, valor: &str, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &mut self.tela else { return };
        if let Some(f) = &mut s.formulario {
            f.profissao.proxima = valor.into();
            cx.notify()
        }
    }

    fn importar_skill(&mut self, cx: &mut Context<Self>) {
        let Tela::Sessao(s) = &self.tela else { return };
        let Some(f) = &s.formulario else { return };
        let chave = f.nome.entity_id();
        let escolher = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Importar SKILL.md".into()),
        });
        cx.spawn(async move |j, cx| {
            let Ok(Ok(Some(arquivos))) = escolher.await else { return };
            let Some(caminho) = arquivos.into_iter().next() else { return };
            let resultado = cx.background_executor().spawn(async move { ler_markdown(&caminho, limites::SKILL) }).await;
            let _ = j.update(cx, |j, cx| {
                let Tela::Sessao(s) = &mut j.tela else { return };
                let Some(f) = s.formulario.as_mut().filter(|f| f.nome.entity_id() == chave && !f.ocupado) else { return };
                match resultado {
                    Ok(md) => {
                        f.profissao.skill.update(cx, |c, cx| c.definir(&md, cx));
                        f.aviso = None;
                    }
                    Err(erro) => f.aviso = Some(erro.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn desenhar_profissao(&self, f: &Formulario, cx: &mut Context<Self>) -> gpui::Div {
        let p = &f.profissao;
        let bloco = div().flex().flex_col().gap_2().child(rotulo_do_campo("Profissão e ferramentas"));
        if p.lista.is_empty() {
            return bloco.child(texto_pequeno(
                if p.carregando {
                    "Carregando profissões…"
                } else {
                    "Biblioteca indisponível. Confira a conexão e a versão do servidor."
                },
                tema::texto_secundario(),
            ));
        }
        let opcao = |o: &Profissao| Opcao { valor: o.funcao.clone(), rotulo: format!("{} {}", o.emblema, o.titulo) };
        let mut opcoes: Vec<_> = p.lista.iter().map(opcao).collect();
        if p.original.is_none() {
            opcoes.insert(0, Opcao { valor: String::new(), rotulo: "Sem profissão".into() })
        }
        let bloco = bloco.child(self.lista_do_formulario("profissao", opcoes, Some(&p.funcao), Self::selecionar_profissao, cx));
        let Some(atual) = p.lista.iter().find(|o| o.funcao == p.funcao) else { return bloco };
        let opcoes = std::iter::once(Opcao { valor: String::new(), rotulo: "Encerrar".into() })
            .chain(p.lista.iter().filter(|o| o.funcao != p.funcao).map(opcao))
            .collect();
        bloco.child(texto_pequeno(atual.ferramentas.clone(),tema::destaque()))
            .child(campo_do_formulario("Nome da profissão",&p.titulo,None,None))
            .child(rotulo_do_campo("Delegar a próxima etapa para"))
            .child(self.lista_do_formulario("proxima",opcoes,Some(&p.proxima),Self::escolher_delegacao,cx))
            .child(campo_do_formulario("SKILL.md",&p.skill,Some("Formato opcional por linha, como @saida tarefa TOTAL-{inteiro} ou @saida canal SIM|NAO. Também vale para conversa. As permissões vêm da profissão."),None))
            .child(div().flex().child(botao("importar-skill","Importar .md",false).debug_selector(||"importar-skill".into())
                .on_click(cx.listener(|j,_,_,cx|j.importar_skill(cx)))))
            .child(campo_do_formulario("MEMORY.md",&p.memoria,Some("Usada na conversa deste bot. No canal você pode compartilhar uma linha com o revisor. Não inclua segredos."),None))
            .child(texto_pequeno("No canal, selecione o primeiro bot e use “Delegar por função”. Uma rotina do Agendador precisa de um destino e de equipe no mesmo ambiente.",tema::texto_secundario()).whitespace_normal())
    }
}
