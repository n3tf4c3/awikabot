//! O ícone do app na área de notificação do Windows, a bandeja. Com ele, fechar a janela só a
//! esconde: o app continua conectado e avisando dos pedidos de aprovação. O menu do ícone abre a
//! janela, liga e desliga o "Abrir com o Windows" e encerra o app.
//!
//! O ícone mora numa janela invisível do próprio app, criada na thread da interface, cujas
//! mensagens a GPUI já despacha. A mesma janela recebe o pedido de outra abertura do app, que a
//! acha pelo nome da classe: mostrar a janela, quando a pessoa abre o app de novo pelo atalho, ou
//! sair, com `--sair`.
//!
//! Fora do Windows não há bandeja: `criar` devolve `None`, e fechar a janela encerra o app.

// O menu e os eventos do ícone só são usados pela parte do Windows; fora dele, só pelos testes.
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

/// O menu do ícone. "Abrir com o Windows" só aparece onde ela existe, marcado quando ligada.
fn itens_do_menu(inicializacao_ligada: Option<bool>) -> Vec<Item> {
    let mut itens = vec![Item::Opcao { id: ID_ABRIR, texto: "Abrir o awikabot", marcado: false }];
    if let Some(ligada) = inicializacao_ligada {
        itens.push(Item::Opcao { id: ID_INICIALIZACAO, texto: "Abrir com o Windows", marcado: ligada });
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

#[cfg(windows)]
pub use plataforma::{criar, esconder, mostrar, pedir_a_instancia_aberta};

#[cfg(windows)]
mod plataforma {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};

    use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, AppendMenuW, CREATESTRUCTW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        FindWindowW, GWLP_USERDATA, GetSystemMetrics, GetWindowLongPtrW, GetWindowThreadProcessId, HICON, IDI_APPLICATION, IMAGE_ICON,
        LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_CHECKED, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassExW,
        RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SW_HIDE, SW_SHOW, SetForegroundWindow, SetMenuDefaultItem, SetWindowLongPtrW,
        ShowWindowAsync, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_NCCREATE, WM_NULL, WNDCLASSEXW,
        WS_EX_TOOLWINDOW, WS_OVERLAPPED,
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
        // vai para a janela pelo parâmetro de criação e é guardado nela em `WM_NCCREATE`; fica
        // vivo enquanto o processo durar, ou é liberado aqui mesmo se a janela não vier, quando
        // nenhuma mensagem dela pode chegar mais.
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
                estado as *const c_void,
            );
            if janela.is_null() {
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
        // SAFETY: em `WM_NCCREATE`, `lparam` aponta para a estrutura de criação, cujo parâmetro é
        // o estado posto por `criar`. Depois disso, o valor guardado na janela é esse estado,
        // que nunca é liberado enquanto a janela existe.
        unsafe {
            if mensagem == WM_NCCREATE {
                let criacao = lparam as *const CREATESTRUCTW;
                SetWindowLongPtrW(janela, GWLP_USERDATA, (*criacao).lpCreateParams as isize);
                return DefWindowProcW(janela, mensagem, wparam, lparam);
            }
            let Some(estado) = (GetWindowLongPtrW(janela, GWLP_USERDATA) as *const Estado).as_ref() else {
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
        let classe = largo(&super::classe(identidade));
        // SAFETY: o texto termina em zero e vive até o fim da busca; a janela achada só recebe
        // uma mensagem postada, que não espera resposta.
        unsafe {
            let janela = FindWindowW(classe.as_ptr(), null());
            if janela.is_null() {
                return false;
            }
            let Some(pedido) = pedido else { return true };
            if pedido == Pedido::Mostrar {
                // Quem a pessoa acabou de abrir pode trazer uma janela para a frente; o app que
                // estava na bandeja, não. Esta abertura passa a ele esse direito.
                let mut processo = 0u32;
                GetWindowThreadProcessId(janela, &mut processo);
                AllowSetForegroundWindow(processo);
            }
            PostMessageW(janela, WM_DE_OUTRA_ABERTURA, pedido as usize, 0) != 0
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

#[cfg(not(windows))]
pub use sem_bandeja::{criar, esconder, mostrar, pedir_a_instancia_aberta};

#[cfg(not(windows))]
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
            assert_eq!(itens[1], Item::Opcao { id: ID_INICIALIZACAO, texto: "Abrir com o Windows", marcado: ligada });
        }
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
        use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

        let identidade = format!("awikabot.teste.{}", std::process::id());
        assert!(!pedir_a_instancia_aberta(&identidade, Some(Pedido::Mostrar)), "nada aberto ainda");
        let (bandeja, mut eventos) = plataforma::criar_janela(&identidade, "awikabot (teste)", None).expect("janela invisível");
        assert!(!bandeja.janela().is_null());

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
}
