//! O ícone do app na área de notificação do Windows, a bandeja. Com ele, fechar a janela só a
//! esconde: o app continua conectado e avisando dos pedidos de aprovação. O menu do ícone abre a
//! janela, liga e desliga o "Abrir com o Windows" e encerra o app.
//!
//! O ícone mora numa janela invisível do próprio app, criada na thread da interface, cujas
//! mensagens a GPUI já despacha. A mesma janela recebe o pedido de outra abertura do app, que a
//! acha pelo nome da classe: mostrar a janela, quando a pessoa abre o app de novo pelo atalho, ou
//! sair, com `--sair`.
//!
//! No macOS, o mesmo papel é do ícone na barra de menus, com o mesmo menu. Fechar a janela também
//! só a esconde, e o ícone no Dock a traz de volta. Uma segunda abertura do app o macOS já
//! entrega ao app aberto, que recebe o pedido como uma reabertura.
//!
//! Nos outros sistemas não há bandeja: `criar` devolve `None`, e fechar a janela encerra o app.

// Parte do menu e dos eventos do ícone só é usada pela parte do Windows; fora dele, só pelos testes.
#![cfg_attr(not(windows), allow(dead_code))]

/// O que a pessoa pediu pelo ícone, ou outra abertura do app pediu por ela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaBandeja {
    Abrir,
    Sair,
}

/// O que uma segunda abertura do app pede à que já está aberta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pedido {
    Mostrar = 1,
    Sair = 2,
}

/// A opção que pede ao app aberto para sair, como o "Sair" do menu.
pub const OPCAO_SAIR: &str = "--sair";

const ID_ABRIR: usize = 1;
const ID_INICIALIZACAO: usize = 2;
const ID_SAIR: usize = 3;

/// Os eventos do ícone na versão 4 da interface da bandeja: clique, Enter ou Espaço nele, e o
/// pedido de menu (botão direito, Shift+F10, tecla de menu).
const NIN_SELECT: u32 = 0x400;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const WM_CONTEXTMENU: u32 = 0x7B;

#[derive(Debug, PartialEq, Eq)]
enum Item {
    Opcao { id: usize, texto: &'static str, marcado: bool },
    Separador,
}

/// O menu do ícone. "Abrir com o Windows" (no macOS, "Abrir ao entrar no Mac") só aparece onde
/// ela existe, marcado quando ligada.
fn itens_do_menu(inicializacao_ligada: Option<bool>) -> Vec<Item> {
    let mut itens = vec![Item::Opcao { id: ID_ABRIR, texto: "Abrir o awikabot", marcado: false }];
    if let Some(ligada) = inicializacao_ligada {
        itens.push(Item::Opcao { id: ID_INICIALIZACAO, texto: crate::inicializacao::NO_MENU, marcado: ligada });
    }
    itens.push(Item::Separador);
    itens.push(Item::Opcao { id: ID_SAIR, texto: "Sair", marcado: false });
    itens
}

#[derive(Debug, PartialEq, Eq)]
enum NoIcone {
    Abrir,
    Menu,
}

fn no_icone(evento: u32) -> Option<NoIcone> {
    match evento {
        NIN_SELECT | NIN_KEYSELECT => Some(NoIcone::Abrir),
        WM_CONTEXTMENU => Some(NoIcone::Menu),
        _ => None,
    }
}

/// A classe da janela invisível. Leva a identidade: o app instalado e o de desenvolvimento não
/// se confundem.
fn classe(identidade: &str) -> String {
    format!("{identidade}.bandeja")
}

/// Quantas janelas com a classe do ícone a busca do app aberto olha, no máximo. O app tem uma
/// só; o teto faz a busca terminar mesmo com outro programa criando e reordenando janelas falsas.
const MAXIMO_DE_CANDIDATAS: usize = 16;

/// A primeira janela aceita entre as que a busca devolve, olhando no máximo `teto` delas. A
/// busca recebe a anterior (`nula` na primeira vez) e devolve a seguinte, ou `nula` no fim.
fn primeira_aceita<J: Copy + PartialEq, P>(
    teto: usize,
    nula: J,
    mut seguinte: impl FnMut(J) -> J,
    mut aceita: impl FnMut(J) -> Option<P>,
) -> Option<(J, P)> {
    let mut anterior = nula;
    for _ in 0..teto {
        let janela = seguinte(anterior);
        if janela == nula {
            return None;
        }
        if let Some(processo) = aceita(janela) {
            return Some((janela, processo));
        }
        anterior = janela;
    }
    None
}

#[cfg(windows)]
pub use plataforma::{criar, esconder, mostrar, pedir_a_instancia_aberta};

#[cfg(windows)]
mod plataforma {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};

    use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
    use windows_sys::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, FindWindowExW,
        GetSystemMetrics, GetWindowThreadProcessId, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_CHECKED,
        MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SW_HIDE, SW_SHOW,
        SetForegroundWindow, SetMenuDefaultItem, ShowWindowAsync, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP,
        WM_NCCREATE, WM_NULL, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    };

    use super::{DaBandeja, ID_ABRIR, ID_INICIALIZACAO, ID_SAIR, Item, NoIcone, Pedido};
    use crate::inicializacao::Inicializacao;

    /// O que o ícone manda à janela invisível.
    const WM_DO_ICONE: u32 = WM_APP + 1;
    /// O que outra abertura do app manda: o `wparam` é o `Pedido`.
    const WM_DE_OUTRA_ABERTURA: u32 = WM_APP + 2;

    /// O ícone na bandeja. Dura o app inteiro: a janela invisível e o estado dela só saem com o
    /// processo. Na saída, `remover` tira o ícone.
    pub struct Bandeja {
        janela: HWND,
        estado: *const Estado,
    }

    /// O que a janela invisível precisa ao receber uma mensagem. Só é lido por referência
    /// compartilhada: o menu do ícone roda um laço de mensagens próprio, e outra mensagem da
    /// mesma janela pode chegar enquanto ele está aberto.
    struct Estado {
        enviar: UnboundedSender<DaBandeja>,
        icone: Cell<NOTIFYICONDATAW>,
        inicializacao: Option<Inicializacao>,
        /// A mensagem que o Windows manda quando a barra de tarefas volta, por exemplo depois de o
        /// Explorer reiniciar: o ícone precisa ser posto de novo.
        barra_recriada: u32,
    }

    impl Estado {
        fn avisar(&self, pedido: DaBandeja) {
            // O receptor só some com o app saindo; aí não há a quem avisar.
            let _ = self.enviar.unbounded_send(pedido);
        }
    }

    thread_local! {
        /// O estado de cada janela de ícone desta thread. Fica aqui, e não guardado na própria
        /// janela: o que mora na janela outro processo pode trocar por mensagem, e isto, não.
        static ESTADOS: RefCell<Vec<(HWND, *const Estado)>> = const { RefCell::new(Vec::new()) };
        /// O estado da janela que esta thread está criando agora, à espera do `WM_NCCREATE` dela.
        static EM_CRIACAO: Cell<*const Estado> = const { Cell::new(null()) };
    }

    fn estado_de(janela: HWND) -> *const Estado {
        ESTADOS.with_borrow(|estados| estados.iter().find(|(de, _)| *de == janela).map_or(null(), |(_, estado)| *estado))
    }

    fn largo(texto: &str) -> Vec<u16> {
        texto.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Põe o ícone na bandeja. `None` se o Windows não deixar: aí o app segue sem ela, e fechar
    /// a janela o encerra, como antes.
    pub fn criar(identidade: &str, dica: &str, inicializacao: Option<Inicializacao>) -> Option<(Bandeja, UnboundedReceiver<DaBandeja>)> {
        let (bandeja, eventos) = criar_janela(identidade, dica, inicializacao)?;
        // SAFETY: o estado vive enquanto a janela existir.
        if unsafe { adicionar(&(*bandeja.estado).icone.get()) } {
            Some((bandeja, eventos))
        } else {
            // Nenhuma mensagem da janela está sendo atendida: ela acabou de ser criada aqui.
            unsafe { bandeja.destruir() };
            None
        }
    }

    /// A janela invisível, com o ícone pronto para ir à bandeja, ainda sem ir.
    pub(super) fn criar_janela(
        identidade: &str,
        dica: &str,
        inicializacao: Option<Inicializacao>,
    ) -> Option<(Bandeja, UnboundedReceiver<DaBandeja>)> {
        let (enviar, receber) = mpsc::unbounded();
        let classe = largo(&super::classe(identidade));
        let titulo = largo(dica);
        // SAFETY: os textos terminam em zero e vivem até o fim das chamadas que os usam. O estado
        // fica à espera em `EM_CRIACAO` durante a criação, que é síncrona, e vai para `ESTADOS` no
        // `WM_NCCREATE` da janela; fica vivo enquanto o processo durar, ou é liberado aqui mesmo
        // se a janela não vier, quando nenhuma mensagem dela pode chegar mais.
        unsafe {
            let instancia = GetModuleHandleW(null());
            let registro = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedimento),
                hInstance: instancia,
                lpszClassName: classe.as_ptr(),
                ..zeroed()
            };
            // Registrar de novo a mesma classe falha; é a criação da janela que diz se ela existe.
            RegisterClassExW(&registro);
            let barra_recriada = RegisterWindowMessageW(largo("TaskbarCreated").as_ptr());
            let estado = Box::into_raw(Box::new(Estado { enviar, icone: Cell::new(zeroed()), inicializacao, barra_recriada }));
            // Uma janela de verdade, que nunca é mostrada: só uma assim recebe o aviso de que a
            // barra de tarefas voltou e é achada pela outra abertura do app.
            EM_CRIACAO.set(estado);
            let janela = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                classe.as_ptr(),
                titulo.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instancia,
                null(),
            );
            EM_CRIACAO.set(null());
            if janela.is_null() {
                // A criação pode ter falhado depois do `WM_NCCREATE`, com o estado já na tabela.
                ESTADOS.with_borrow_mut(|estados| estados.retain(|(_, de)| !std::ptr::eq(*de, estado)));
                drop(Box::from_raw(estado));
                return None;
            }
            let mut icone: NOTIFYICONDATAW = zeroed();
            icone.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            icone.hWnd = janela;
            icone.uID = 1;
            icone.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            icone.uCallbackMessage = WM_DO_ICONE;
            icone.hIcon = carregar_icone(instancia);
            for (destino, unidade) in icone.szTip.iter_mut().zip(dica.encode_utf16().take(127)) {
                *destino = unidade;
            }
            icone.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            (*estado).icone.set(icone);
            Some((Bandeja { janela, estado }, receber))
        }
    }

    impl Bandeja {
        /// Desfaz a janela e libera o estado.
        ///
        /// # Safety
        ///
        /// Só quando nenhuma mensagem dela está sendo atendida: o estado sai junto.
        pub(super) unsafe fn destruir(self) {
            // SAFETY: quem chama garante que nenhuma mensagem da janela está em andamento; depois
            // de `DestroyWindow`, nenhuma outra chega, e o estado pode sair.
            unsafe {
                DestroyWindow(self.janela);
                ESTADOS.with_borrow_mut(|estados| estados.retain(|(de, _)| *de != self.janela));
                drop(Box::from_raw(self.estado as *mut Estado));
            }
        }

        /// Tira o ícone da bandeja. Chamado na saída do app: sem isso, o ícone ficaria lá até o
        /// mouse passar por cima dele.
        pub fn remover(&self) {
            // SAFETY: o estado vive enquanto o processo durar; o ícone é o que foi posto.
            unsafe {
                let icone = (*self.estado).icone.get();
                Shell_NotifyIconW(NIM_DELETE, &icone);
            }
        }

        #[cfg(test)]
        pub(super) fn janela(&self) -> HWND {
            self.janela
        }
    }

    /// O ícone do executável, o de número 1 (`build.rs`), no tamanho pequeno do sistema. Sem
    /// ele, o genérico de aplicativo.
    unsafe fn carregar_icone(instancia: *mut c_void) -> HICON {
        // SAFETY: o número 1 vai como nome de recurso, que é como a API recebe um número; as
        // medidas são as do sistema.
        unsafe {
            let do_app = LoadImageW(
                instancia,
                std::ptr::without_provenance::<u16>(1),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            );
            if do_app.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { do_app }
        }
    }

    unsafe fn adicionar(icone: &NOTIFYICONDATAW) -> bool {
        // SAFETY: `icone` está preenchido, com o tamanho da estrutura.
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, icone) == 0 {
                return false;
            }
            Shell_NotifyIconW(NIM_SETVERSION, icone);
        }
        true
    }

    unsafe extern "system" fn procedimento(janela: HWND, mensagem: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: o estado achado em `ESTADOS` é o posto por `criar_janela` para esta janela, que
        // nunca é liberado enquanto ela existe.
        unsafe {
            if mensagem == WM_NCCREATE {
                // Só vale o da criação que esta thread está fazendo; outro, mandado de fora
                // depois, não troca nada nem chega ao Windows com um ponteiro que não é dele.
                let pendente = EM_CRIACAO.replace(null());
                if pendente.is_null() {
                    return 0;
                }
                ESTADOS.with_borrow_mut(|estados| estados.push((janela, pendente)));
                return DefWindowProcW(janela, mensagem, wparam, lparam);
            }
            let Some(estado) = estado_de(janela).as_ref() else {
                return DefWindowProcW(janela, mensagem, wparam, lparam);
            };
            match mensagem {
                WM_DO_ICONE => {
                    // Na versão 4, o evento vem na metade de baixo do `lparam`, e o ponto do
                    // menu, no `wparam`.
                    match super::no_icone((lparam as usize & 0xFFFF) as u32) {
                        Some(NoIcone::Abrir) => estado.avisar(DaBandeja::Abrir),
                        Some(NoIcone::Menu) => mostrar_menu(janela, estado, wparam),
                        None => {}
                    }
                    0
                }
                WM_DE_OUTRA_ABERTURA => {
                    if wparam == Pedido::Mostrar as usize {
                        estado.avisar(DaBandeja::Abrir);
                    } else if wparam == Pedido::Sair as usize {
                        estado.avisar(DaBandeja::Sair);
                    }
                    0
                }
                outra if outra == estado.barra_recriada && outra != 0 => {
                    adicionar(&estado.icone.get());
                    0
                }
                _ => DefWindowProcW(janela, mensagem, wparam, lparam),
            }
        }
    }

    unsafe fn mostrar_menu(janela: HWND, estado: &Estado, wparam: WPARAM) {
        let x = (wparam & 0xFFFF) as u16 as i16 as i32;
        let y = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
        let ligada = estado.inicializacao.as_ref().map(Inicializacao::ligada);
        // SAFETY: o menu é criado, usado e destruído aqui; cada texto termina em zero e vive até
        // o fim da chamada que o copia para o menu.
        let escolhido = unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            for item in super::itens_do_menu(ligada) {
                match item {
                    Item::Opcao { id, texto, marcado } => {
                        let texto = largo(texto);
                        AppendMenuW(menu, MF_STRING | if marcado { MF_CHECKED } else { 0 }, id, texto.as_ptr());
                    }
                    Item::Separador => {
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                    }
                }
            }
            SetMenuDefaultItem(menu, ID_ABRIR as u32, 0);
            // Sem a janela na frente, o menu não fecha quando a pessoa clica fora dele.
            SetForegroundWindow(janela);
            let escolhido = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, x, y, janela, null());
            PostMessageW(janela, WM_NULL, 0, 0);
            DestroyMenu(menu);
            escolhido
        };
        match escolhido as usize {
            ID_ABRIR => estado.avisar(DaBandeja::Abrir),
            ID_SAIR => estado.avisar(DaBandeja::Sair),
            // O próximo menu lê o registro de novo: a marca mostra o que ficou valendo.
            ID_INICIALIZACAO => {
                if let Some(inicializacao) = &estado.inicializacao {
                    let _ = inicializacao.alternar();
                }
            }
            _ => {}
        }
    }

    /// Se o app já está aberto, passa a ele o pedido desta abertura e devolve `true`: esta não
    /// precisa abrir. Sem pedido, só diz se há outra aberta.
    pub fn pedir_a_instancia_aberta(identidade: &str, pedido: Option<Pedido>) -> bool {
        let Some((janela, processo)) = janela_deste_app(identidade) else { return false };
        let Some(pedido) = pedido else { return true };
        // SAFETY: a janela achada só recebe uma mensagem postada, que não espera resposta.
        unsafe {
            if pedido == Pedido::Mostrar {
                // Quem a pessoa acabou de abrir pode trazer uma janela para a frente; o app que
                // estava na bandeja, não. Esta abertura passa a ele esse direito.
                AllowSetForegroundWindow(processo);
            }
            PostMessageW(janela, WM_DE_OUTRA_ABERTURA, pedido as usize, 0) != 0
        }
    }

    /// A janela do ícone do app aberto, e o processo dela. Qualquer programa pode criar uma janela
    /// com a mesma classe; só vale a de um processo que roda este mesmo executável, com
    /// integridade igual ou maior que a desta abertura. Sem nenhuma assim entre as primeiras
    /// `MAXIMO_DE_CANDIDATAS`, esta abre normalmente.
    fn janela_deste_app(identidade: &str) -> Option<(HWND, u32)> {
        let classe = largo(&super::classe(identidade));
        let este = Este::agora()?;
        super::primeira_aceita(
            super::MAXIMO_DE_CANDIDATAS,
            null_mut(),
            // SAFETY: o texto termina em zero e vive até o fim da busca; a anterior é nula ou uma
            // janela devolvida pela busca.
            |anterior| unsafe { FindWindowExW(null_mut(), anterior, classe.as_ptr(), null()) },
            |janela| {
                let mut processo = 0u32;
                // SAFETY: `processo` é um destino válido.
                unsafe { GetWindowThreadProcessId(janela, &mut processo) };
                (processo != 0 && este.reconhece(processo)).then_some(processo)
            },
        )
    }

    /// Este processo como a busca o compara com os outros, lido uma vez por busca: o executável,
    /// pelo nome que o núcleo guarda, e a integridade.
    struct Este {
        executavel: Vec<u16>,
        integridade: u32,
    }

    impl Este {
        fn agora() -> Option<Self> {
            // SAFETY: o do processo atual é um pseudo-identificador, que não se fecha.
            unsafe {
                let este = GetCurrentProcess();
                Some(Self { executavel: executavel_de(este)?, integridade: integridade_de(este)? })
            }
        }

        /// O processo roda este mesmo executável, com integridade igual ou maior. A integridade
        /// vem antes, por ser só a ficha. Os dois caminhos vêm do núcleo, como ele os guardou ao
        /// abrir cada processo: a comparação não toca no disco nem na rede.
        fn reconhece(&self, processo: u32) -> bool {
            // SAFETY: o identificador aberto é usado só nas consultas abaixo e fechado antes de sair.
            unsafe {
                let aberto = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, processo);
                if aberto.is_null() {
                    return false;
                }
                let reconhecido = integridade_de(aberto).is_some_and(|dele| dele >= self.integridade)
                    && executavel_de(aberto).is_some_and(|dele| mesmo_caminho(&dele, &self.executavel));
                CloseHandle(aberto);
                reconhecido
            }
        }
    }

    /// O processo roda este mesmo executável, com integridade igual ou maior que a deste. A busca
    /// usa `Este` direto, lido uma vez; isto é a mesma regra para um processo só.
    #[cfg(test)]
    pub(super) fn processo_deste_app(processo: u32) -> bool {
        Este::agora().is_some_and(|este| este.reconhece(processo))
    }

    /// Os dois caminhos são iguais, sem diferenciar maiúsculas, como o sistema de arquivos.
    fn mesmo_caminho(um: &[u16], outro: &[u16]) -> bool {
        // SAFETY: cada texto vai com o próprio tamanho, sem depender do zero final.
        unsafe { CompareStringOrdinal(um.as_ptr(), um.len() as i32, outro.as_ptr(), outro.len() as i32, 1) == CSTR_EQUAL }
    }

    /// O caminho do executável do processo, como o núcleo o guardou ao abri-lo.
    unsafe fn executavel_de(processo: HANDLE) -> Option<Vec<u16>> {
        let mut caminho = vec![0u16; 32_768];
        let mut tamanho = caminho.len() as u32;
        // SAFETY: `caminho` tem `tamanho` unidades, e a API escreve no máximo isso.
        if unsafe { QueryFullProcessImageNameW(processo, PROCESS_NAME_WIN32, caminho.as_mut_ptr(), &mut tamanho) } == 0 {
            return None;
        }
        caminho.truncate(tamanho as usize);
        Some(caminho)
    }

    /// O nível de integridade do processo: o último número do rótulo obrigatório da ficha dele.
    unsafe fn integridade_de(processo: HANDLE) -> Option<u32> {
        // SAFETY: a ficha é aberta só para consulta e fechada antes de sair; o rótulo é lido de
        // um destino do tamanho que a própria API pediu, alinhado para a estrutura.
        unsafe {
            let mut ficha: HANDLE = null_mut();
            if OpenProcessToken(processo, TOKEN_QUERY, &mut ficha) == 0 {
                return None;
            }
            let mut tamanho = 0u32;
            GetTokenInformation(ficha, TokenIntegrityLevel, null_mut(), 0, &mut tamanho);
            let mut dados = vec![0u64; (tamanho as usize).div_ceil(8).max(1)];
            let lido = GetTokenInformation(ficha, TokenIntegrityLevel, dados.as_mut_ptr().cast(), tamanho, &mut tamanho);
            CloseHandle(ficha);
            if lido == 0 {
                return None;
            }
            let rotulo = &*(dados.as_ptr() as *const TOKEN_MANDATORY_LABEL);
            let partes = *GetSidSubAuthorityCount(rotulo.Label.Sid);
            if partes == 0 {
                return None;
            }
            Some(*GetSidSubAuthority(rotulo.Label.Sid, u32::from(partes) - 1))
        }
    }

    fn janela_do_sistema(window: &Window) -> Option<HWND> {
        // A janela do sistema, e não a da GPUI, que tem um método com o mesmo nome.
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(janela) => Some(janela.hwnd.get() as HWND),
            _ => None,
        }
    }

    // Esconder e mostrar vão pela fila de mensagens, depois que a GPUI terminar o que está
    // fazendo: a troca na hora mandaria à janela, no meio de um fechamento ou de uma atualização
    // da própria GPUI, mensagens de ativação que ela atenderia de novo por dentro.

    /// Esconde a janela do app, que também sai da barra de tarefas. Nos testes, sem janela do
    /// sistema, não faz nada.
    pub fn esconder(window: &Window) {
        if let Some(janela) = janela_do_sistema(window) {
            // SAFETY: a janela é a do app, viva enquanto `window` existir.
            unsafe { ShowWindowAsync(janela, SW_HIDE) };
        }
    }

    /// Mostra de novo a janela escondida. Trazê-la para a frente é da GPUI.
    pub fn mostrar(window: &Window) {
        if let Some(janela) = janela_do_sistema(window) {
            // SAFETY: a janela é a do app, viva enquanto `window` existir.
            unsafe { ShowWindowAsync(janela, SW_SHOW) };
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::{avisar_reabertura, criar, esconder, mostrar, pedir_a_instancia_aberta};

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
    use gpui::Window;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem,
        NSVariableStatusItemLength, NSView, NSWindow,
    };
    use objc2_foundation::{NSData, NSSize, NSString};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::{DaBandeja, ID_ABRIR, ID_INICIALIZACAO, ID_SAIR, Item, Pedido, itens_do_menu};
    use crate::inicializacao::Inicializacao;

    /// O desenho do ícone na barra de menus: só a letra, numa tinta, que o macOS pinta na cor da
    /// barra. Sai do gerador de `distribuicao/macos`.
    const IMAGEM: &[u8] = include_bytes!("../recursos/barra-de-menus.png");
    /// O lado do ícone na barra, em pontos. A imagem tem o dobro, para as telas de alta densidade.
    const LADO: f64 = 18.0;

    /// O ícone na barra de menus, enquanto o app durar.
    pub struct Bandeja {
        item: Retained<NSStatusItem>,
        _menu: Retained<NSMenu>,
        _alvo: Retained<Alvo>,
    }

    impl Bandeja {
        pub fn remover(&self) {
            NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
        }
    }

    struct Estado {
        remetente: UnboundedSender<DaBandeja>,
        inicializacao: Option<Inicializacao>,
    }

    thread_local! {
        /// Quem recebe a reabertura do app pelo Dock ou pelo Finder: o mesmo canal do menu do ícone.
        static REABERTURA: RefCell<Option<UnboundedSender<DaBandeja>>> = const { RefCell::new(None) };
    }

    fn marca(ligada: bool) -> isize {
        if ligada { NSControlStateValueOn } else { NSControlStateValueOff }
    }

    define_class!(
        // SAFETY: `NSObject` não pede nada de quem herda dele, e `Alvo` não implementa `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "AwikabotMenuDaBarra"]
        #[ivars = Estado]
        struct Alvo;

        unsafe impl NSObjectProtocol for Alvo {}

        unsafe impl NSMenuDelegate for Alvo {
            /// Antes de o menu abrir, a marca do "Abrir ao entrar no Mac" é lida de novo: a pessoa
            /// pode tê-la mudado nos Ajustes do Sistema.
            #[unsafe(method(menuNeedsUpdate:))]
            fn menu_needs_update(&self, menu: &NSMenu) {
                if let (Some(inicializacao), Some(item)) = (&self.ivars().inicializacao, menu.itemWithTag(ID_INICIALIZACAO as isize)) {
                    item.setState(marca(inicializacao.ligada()));
                }
            }
        }

        impl Alvo {
            /// Um item do menu foi escolhido; o número dele diz qual.
            #[unsafe(method(escolher:))]
            fn escolher(&self, item: &NSMenuItem) {
                let estado = self.ivars();
                match usize::try_from(item.tag()) {
                    Ok(ID_ABRIR) => {
                        let _ = estado.remetente.unbounded_send(DaBandeja::Abrir);
                    }
                    Ok(ID_SAIR) => {
                        let _ = estado.remetente.unbounded_send(DaBandeja::Sair);
                    }
                    Ok(ID_INICIALIZACAO) => {
                        if let Some(inicializacao) = &estado.inicializacao {
                            let _ = inicializacao.alternar();
                            item.setState(marca(inicializacao.ligada()));
                        }
                    }
                    _ => {}
                }
            }
        }
    );

    impl Alvo {
        fn novo(mtm: MainThreadMarker, estado: Estado) -> Retained<Self> {
            let alvo = Self::alloc(mtm).set_ivars(estado);
            // SAFETY: o `init` de `NSObject`, sobre o objeto recém-alocado.
            unsafe { msg_send![super(alvo), init] }
        }
    }

    /// Põe o ícone na barra de menus. `None` fora da thread principal ou se o macOS não der o
    /// lugar: aí fechar a janela encerra o app, como sem bandeja.
    pub fn criar(_identidade: &str, dica: &str, inicializacao: Option<Inicializacao>) -> Option<(Bandeja, UnboundedReceiver<DaBandeja>)> {
        let mtm = MainThreadMarker::new()?;
        let (remetente, eventos) = mpsc::unbounded();
        REABERTURA.with(|reabertura| *reabertura.borrow_mut() = Some(remetente.clone()));
        let ligada = inicializacao.as_ref().map(Inicializacao::ligada);
        let alvo = Alvo::novo(mtm, Estado { remetente, inicializacao });
        let alvo_dos_itens: &AnyObject = &alvo;

        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*alvo)));
        for item in itens_do_menu(ligada) {
            let entrada = match item {
                Item::Separador => NSMenuItem::separatorItem(mtm),
                Item::Opcao { id, texto, marcado } => {
                    // SAFETY: o título e o atalho vazio são textos válidos; a ação é um método do alvo.
                    let entrada = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(texto),
                            Some(sel!(escolher:)),
                            &NSString::new(),
                        )
                    };
                    entrada.setTag(id as isize);
                    entrada.setState(marca(marcado));
                    // SAFETY: o alvo vive com a bandeja, que guarda o menu e o item.
                    unsafe { entrada.setTarget(Some(alvo_dos_itens)) };
                    entrada
                }
            };
            menu.addItem(&entrada);
        }

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let botao = item.button(mtm)?;
        let imagem = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(IMAGEM))?;
        imagem.setSize(NSSize::new(LADO, LADO));
        imagem.setTemplate(true);
        botao.setImage(Some(&imagem));
        botao.setToolTip(Some(&NSString::from_str(dica)));
        item.setMenu(Some(&menu));
        Some((Bandeja { item, _menu: menu, _alvo: alvo }, eventos))
    }

    /// O macOS abriu o app de novo com ele já aberto (o ícone no Dock, o Finder, o Launchpad):
    /// a janela volta, como pelo "Abrir o awikabot" do menu.
    pub fn avisar_reabertura() {
        REABERTURA.with(|reabertura| {
            if let Some(remetente) = reabertura.borrow().as_ref() {
                let _ = remetente.unbounded_send(DaBandeja::Abrir);
            }
        });
    }

    /// O macOS já não abre um segundo app do mesmo pacote: a segunda abertura chega ao aberto
    /// como reabertura. Não há o que pedir.
    pub fn pedir_a_instancia_aberta(_identidade: &str, _pedido: Option<Pedido>) -> bool {
        false
    }

    /// A janela do sistema por trás da janela da GPUI.
    fn janela_do_sistema(window: &Window) -> Option<Retained<NSWindow>> {
        let RawWindowHandle::AppKit(alca) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
        // SAFETY: a vista é a da janela do app, viva enquanto `window` existir.
        let vista = unsafe { alca.ns_view.cast::<NSView>().as_ref() };
        vista.window()
    }

    /// Tira a janela da tela, sem fechá-la: o app continua aberto, no Dock e na barra de menus.
    pub fn esconder(window: &Window) {
        if let Some(janela) = janela_do_sistema(window) {
            janela.orderOut(None);
        }
    }

    pub fn mostrar(window: &Window) {
        if let Some(janela) = janela_do_sistema(window) {
            janela.makeKeyAndOrderFront(None);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub use sem_bandeja::{criar, esconder, mostrar, pedir_a_instancia_aberta};

#[cfg(not(any(windows, target_os = "macos")))]
mod sem_bandeja {
    use futures::channel::mpsc::UnboundedReceiver;
    use gpui::Window;

    use super::{DaBandeja, Pedido};
    use crate::inicializacao::Inicializacao;

    pub enum Bandeja {}

    impl Bandeja {
        pub fn remover(&self) {}
    }

    pub fn criar(_identidade: &str, _dica: &str, _inicializacao: Option<Inicializacao>) -> Option<(Bandeja, UnboundedReceiver<DaBandeja>)> {
        None
    }

    pub fn pedir_a_instancia_aberta(_identidade: &str, _pedido: Option<Pedido>) -> bool {
        false
    }

    pub fn esconder(_window: &Window) {}

    pub fn mostrar(_window: &Window) {}
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn o_menu_tem_abrir_e_sair_e_a_inicializacao_so_onde_ela_existe() {
        assert_eq!(
            itens_do_menu(None),
            vec![
                Item::Opcao { id: ID_ABRIR, texto: "Abrir o awikabot", marcado: false },
                Item::Separador,
                Item::Opcao { id: ID_SAIR, texto: "Sair", marcado: false },
            ]
        );
        for ligada in [false, true] {
            let itens = itens_do_menu(Some(ligada));
            assert_eq!(itens.len(), 4);
            assert_eq!(itens[1], Item::Opcao { id: ID_INICIALIZACAO, texto: crate::inicializacao::NO_MENU, marcado: ligada });
        }
        let esperado = if cfg!(target_os = "macos") { "Abrir ao entrar no Mac" } else { "Abrir com o Windows" };
        assert_eq!(crate::inicializacao::NO_MENU, esperado);
    }

    #[test]
    fn clique_e_teclado_abrem_e_o_pedido_de_menu_mostra_o_menu() {
        assert_eq!(no_icone(NIN_SELECT), Some(NoIcone::Abrir));
        assert_eq!(no_icone(NIN_KEYSELECT), Some(NoIcone::Abrir));
        assert_eq!(no_icone(WM_CONTEXTMENU), Some(NoIcone::Menu));
        // O mouse passando por cima, o botão descendo e a dica abrindo não pedem nada.
        for outro in [0x200, 0x201, 0x202, 0x204, 0x406, 0x407] {
            assert_eq!(no_icone(outro), None, "{outro:#x}");
        }
    }

    #[test]
    fn a_busca_do_app_aberto_termina_mesmo_com_janelas_falsas_sem_fim() {
        // Uma busca que sempre devolve outra janela, nenhuma aceita: para no teto.
        let mut olhadas = 0;
        let achada = primeira_aceita(
            MAXIMO_DE_CANDIDATAS,
            0usize,
            |anterior| anterior % 3 + 1,
            |_| {
                olhadas += 1;
                None::<u32>
            },
        );
        assert_eq!(achada, None);
        assert_eq!(olhadas, MAXIMO_DE_CANDIDATAS);
        // A de verdade depois de falsas é achada; o fim da lista encerra a busca.
        assert_eq!(
            primeira_aceita(MAXIMO_DE_CANDIDATAS, 0usize, |anterior| anterior + 1, |janela| (janela == 5).then_some(42)),
            Some((5, 42))
        );
        assert_eq!(
            primeira_aceita(MAXIMO_DE_CANDIDATAS, 0usize, |anterior| if anterior < 3 { anterior + 1 } else { 0 }, |_| None::<u32>),
            None
        );
        // Além do teto, nem a de verdade conta: a abertura segue sozinha.
        assert_eq!(
            primeira_aceita(MAXIMO_DE_CANDIDATAS, 0usize, |anterior| anterior + 1, |janela| (janela > MAXIMO_DE_CANDIDATAS).then_some(1)),
            None
        );
    }

    #[test]
    fn a_classe_separa_o_app_instalado_do_de_desenvolvimento() {
        assert_ne!(classe("awikabot.desktop"), classe("awikabot.desktop.desenvolvimento"));
    }

    /// A janela invisível de verdade: outra abertura a acha pela classe e o pedido chega como
    /// evento. O ícone em si não vai à bandeja aqui: ele depende da barra de tarefas, que a CI
    /// pode não ter; é visto no app de verdade e no QA do Sandbox.
    #[cfg(windows)]
    #[test]
    fn outra_abertura_acha_o_app_aberto_e_os_pedidos_chegam_como_eventos() {
        use futures::StreamExt;
        use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW, WM_NCCREATE};

        let identidade = format!("awikabot.teste.{}", std::process::id());
        assert!(!pedir_a_instancia_aberta(&identidade, Some(Pedido::Mostrar)), "nada aberto ainda");
        let (bandeja, mut eventos) = plataforma::criar_janela(&identidade, "awikabot (teste)", None).expect("janela invisível");
        assert!(!bandeja.janela().is_null());
        // Um `WM_NCCREATE` mandado depois da criação, como outro processo poderia mandar, não troca
        // o estado da janela nem chega ao Windows com o ponteiro de quem mandou.
        // SAFETY: a janela é a deste teste; o `lparam` nulo não é lido.
        let resposta = unsafe { SendMessageW(bandeja.janela(), WM_NCCREATE, 0, 0) };
        assert_eq!(resposta, 0, "o pedido de fora é recusado");

        assert!(pedir_a_instancia_aberta(&identidade, None), "sem pedido, só diz que há outra aberta");
        assert!(pedir_a_instancia_aberta(&identidade, Some(Pedido::Mostrar)));
        assert!(pedir_a_instancia_aberta(&identidade, Some(Pedido::Sair)));
        // As mensagens foram postadas para esta thread: despachá-las é o que a GPUI faz no app.
        let mut mensagem: MSG = unsafe { std::mem::zeroed() };
        // SAFETY: `mensagem` é um destino válido; as mensagens despachadas são da janela de teste.
        while unsafe { PeekMessageW(&mut mensagem, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe { DispatchMessageW(&mensagem) };
        }
        let recebidos: Vec<DaBandeja> =
            futures::executor::block_on(async { vec![eventos.next().await.expect("primeiro"), eventos.next().await.expect("segundo")] });
        assert_eq!(recebidos, [DaBandeja::Abrir, DaBandeja::Sair]);
        // SAFETY: as mensagens já foram todas despachadas; nenhuma está em andamento.
        unsafe { bandeja.destruir() };
        assert!(!pedir_a_instancia_aberta(&identidade, None), "sem a janela, nada fica para ser achado");
    }

    /// Só um processo deste mesmo executável, com integridade igual ou maior, conta como o app
    /// aberto. Outro programa com uma janela da mesma classe não faz esta abertura desistir.
    #[cfg(windows)]
    #[test]
    fn so_um_processo_deste_executavel_conta_como_o_app_aberto() {
        assert!(plataforma::processo_deste_app(std::process::id()), "este processo roda este executável");
        let mut outro = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "ping", "-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("processo de outro executável");
        let de_outro = plataforma::processo_deste_app(outro.id());
        let _ = outro.kill();
        let _ = outro.wait();
        assert!(!de_outro, "um processo de outro executável não é o app aberto");
        assert!(!plataforma::processo_deste_app(0), "nem um processo que não se deixa abrir");
    }
}
