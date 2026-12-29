use super::ffi::{
    AppendMenuW, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    BST_CHECKED, BST_UNCHECKED, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE,
    CreateFontW, CreateMutexW, CreatePopupMenu, CreateWindowExW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DefWindowProcW, DeleteObject, DestroyMenu, DestroyWindow, DispatchMessageW,
    ERROR_ALREADY_EXISTS, ES_AUTOHSCROLL, ES_LEFT, ES_READONLY, EnableWindow, FW_BOLD, FW_NORMAL,
    FW_SEMIBOLD, GetCursorPos, GetLastError, GetMessageW, GetModuleHandleW, GetOpenFileNameW,
    GetSysColorBrush, GetSystemMetrics, HFONT, HICON, HINSTANCE, HWND, IDC_ARROW, IMAGE_ICON,
    ICON_BIG, ICON_SMALL, IsWindowVisible, KillTimer, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT,
    LB_SETCURSEL, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, LPARAM, LR_DEFAULTSIZE, LR_SHARED, LRESULT,
    LoadCursorW, LoadImageW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MSG, MessageBoxW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_PATHMUSTEXIST, OPENFILENAMEW, OUT_DEFAULT_PRECIS, POINT, PostMessageW, PostQuitMessage,
    RegisterClassExW, SW_HIDE, SW_RESTORE, SW_SHOW, SendMessageW, SetBkMode, SetForegroundWindow,
    SetTimer, SetWindowTextW, Shell_NotifyIconW, ShellExecuteW, ShowWindow, SS_LEFT, TPM_BOTTOMALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TRANSPARENT, TrackPopupMenu, TranslateMessage,
    UINT, UpdateWindow, WM_APP, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_SETFONT, WM_SETICON, WM_TIMER, WNDCLASSEXW, WPARAM,
    WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL, copy_wide_fixed, to_wide,
};
use super::http::SiteEndpoint;
use super::shortcuts::{ShortcutLocation, apply_shortcuts, is_packaged_app, shortcut_exists};
use super::storage::{APP_ID, APP_NAME, AgentSettings, DEFAULT_SITE_URL, fc27_saves_dir, load_settings, save_settings};
use super::sync::{
    DetectedCareer, PairingSession, PollStatus, SyncCache, detect_careers, inspect_save,
    poll_device_pairing, start_device_pairing, sync_once,
};
use std::path::Path;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const WM_TRAY_ICON: UINT = WM_APP + 1;
const WM_SYNC_UPDATE: UINT = WM_APP + 2;
const WM_PAIR_UPDATE: UINT = WM_APP + 3;

const TIMER_SYNC: usize = 1;
const TIMER_PAIR_POLL: usize = 2;

const MENU_OPEN_SITE: usize = 1001;
const MENU_SYNC_NOW: usize = 1002;
const MENU_CONFIG: usize = 1003;
const MENU_EXIT: usize = 1004;

const CTRL_BTN_CONNECT: usize = 2001;
const CTRL_EDIT_CODE: usize = 2002;
const CTRL_LBL_ACCOUNT: usize = 2003;
const CTRL_LIST_CAREERS: usize = 2004;
const CTRL_BTN_REFRESH: usize = 2005;
const CTRL_BTN_BROWSE: usize = 2006;
const CTRL_CHK_APPLY: usize = 2007;
const CTRL_BTN_SAVE: usize = 2008;
const CTRL_LBL_STATUS: usize = 2009;
const CTRL_CHK_START_MENU: usize = 2010;
const CTRL_CHK_DESKTOP: usize = 2011;

struct AppState {
    hwnd: usize,
    icon: usize,
    font_regular: usize,
    font_bold: usize,
    font_code: usize,
    lbl_account: usize,
    btn_connect: usize,
    edit_code: usize,
    list_careers: usize,
    chk_apply: usize,
    chk_start_menu: usize,
    chk_desktop: usize,
    lbl_status: usize,
    packaged: bool,
    settings: AgentSettings,
    careers: Vec<DetectedCareer>,
    pairing: Option<PairingSession>,
    pair_busy: bool,
    sync_busy: bool,
    status_text: String,
    cache: SyncCache,
}

static STATE: OnceLock<Arc<Mutex<AppState>>> = OnceLock::new();

fn app_state() -> &'static Arc<Mutex<AppState>> {
    STATE.get().expect("UI state initialized")
}

fn open_url(url: &str) {
    let op = to_wide("open");
    let target = to_wide(url);
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOW,
        );
    }
}

fn show_message(hwnd: HWND, title: &str, text: &str, error: bool) {
    let t = to_wide(title);
    let m = to_wide(text);
    unsafe {
        MessageBoxW(
            hwnd,
            m.as_ptr(),
            t.as_ptr(),
            MB_OK | if error { MB_ICONERROR } else { MB_ICONINFORMATION },
        );
    }
}

fn set_ctrl_text(hwnd_raw: usize, text: &str) {
    if hwnd_raw == 0 {
        return;
    }
    let w = to_wide(text);
    unsafe {
        SetWindowTextW(hwnd_raw as HWND, w.as_ptr());
    }
}

fn update_tray_tooltip(hwnd: HWND, icon: HICON, tip: &str, balloon: Option<(&str, &str)>) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_TIP | NIF_ICON | if balloon.is_some() { NIF_INFO } else { 0 };
    nid.hIcon = icon;
    copy_wide_fixed(&mut nid.szTip, tip);
    if let Some((title, body)) = balloon {
        copy_wide_fixed(&mut nid.szInfoTitle, title);
        copy_wide_fixed(&mut nid.szInfo, body);
        nid.dwInfoFlags = NIIF_INFO;
    }
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn populate_careers_ui(st: &mut AppState) {
    st.careers = detect_careers(st.settings.save.as_deref());
    let lb = st.list_careers as HWND;
    unsafe {
        SendMessageW(lb, LB_RESETCONTENT, 0, 0);
    }
    let mut selected: isize = -1;
    for (idx, c) in st.careers.iter().enumerate() {
        let label = to_wide(&c.display_label());
        unsafe {
            SendMessageW(lb, LB_ADDSTRING, 0, label.as_ptr() as LPARAM);
        }
        if st.settings.save.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&c.path.to_string_lossy())) {
            selected = idx as isize;
        }
    }
    if selected < 0 && !st.careers.is_empty() {
        selected = 0;
    }
    if selected >= 0 {
        unsafe {
            SendMessageW(lb, LB_SETCURSEL, selected as usize, 0);
        }
    }
}

fn set_checkbox(hwnd_raw: usize, checked: bool) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        SendMessageW(
            hwnd_raw as HWND,
            BM_SETCHECK,
            if checked { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
    }
}

fn is_checkbox_checked(hwnd_raw: usize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    unsafe { SendMessageW(hwnd_raw as HWND, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
}

fn refresh_shortcut_checkboxes(st: &AppState, first_setup: bool) {
    if st.packaged {
        set_checkbox(st.chk_start_menu, false);
        set_checkbox(st.chk_desktop, false);
        unsafe {
            EnableWindow(st.chk_start_menu as HWND, 0);
            EnableWindow(st.chk_desktop as HWND, 0);
        }
        return;
    }
    if first_setup {
        set_checkbox(st.chk_start_menu, true);
        set_checkbox(st.chk_desktop, true);
    } else {
        set_checkbox(st.chk_start_menu, shortcut_exists(ShortcutLocation::StartMenu));
        set_checkbox(st.chk_desktop, shortcut_exists(ShortcutLocation::Desktop));
    }
}

fn refresh_account_labels(st: &AppState) {
    if st.settings.get_token().is_some() {
        set_ctrl_text(st.lbl_account, "Conta conectada ao ChatFC27.");
        set_ctrl_text(st.btn_connect, "Reconectar conta");
    } else if let Some(pair) = &st.pairing {
        set_ctrl_text(
            st.lbl_account,
            "Confirme o código abaixo no navegador (já abrimos o site para você):",
        );
        set_ctrl_text(st.edit_code, &pair.user_code);
    } else {
        set_ctrl_text(
            st.lbl_account,
            "1. Clique abaixo para conectar sua conta grátis do ChatFC27:",
        );
        set_ctrl_text(st.btn_connect, "Conectar minha conta");
        set_ctrl_text(st.edit_code, "----");
    }
}

fn trigger_sync(force: bool) {
    let state_arc = Arc::clone(app_state());
    {
        let mut st = state_arc.lock().unwrap();
        if st.sync_busy || st.settings.get_token().is_none() || st.settings.save.is_none() {
            return;
        }
        st.sync_busy = true;
    }
    thread::spawn(move || {
        let (mut settings_copy, mut cache_copy, hwnd_raw) = {
            let st = state_arc.lock().unwrap();
            (st.settings.clone(), st.cache.clone(), st.hwnd)
        };
        let result = sync_once(&mut settings_copy, &mut cache_copy, force);
        {
            let mut st = state_arc.lock().unwrap();
            st.sync_busy = false;
            st.settings.install_secret_dpapi = settings_copy.install_secret_dpapi;
            st.cache = cache_copy;
            match result {
                Ok(outcome) => {
                    if !outcome.club.is_empty() {
                        st.status_text = format!("Sincronizado: {}", outcome.club);
                    }
                }
                Err(err) => {
                    st.status_text = err;
                }
            }
        }
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_SYNC_UPDATE, 0, 0);
        }
    });
}

fn trigger_pairing_start() {
    let state_arc = Arc::clone(app_state());
    let (mut settings_copy, hwnd_raw) = {
        let mut st = state_arc.lock().unwrap();
        if st.pair_busy {
            return;
        }
        st.pair_busy = true;
        set_ctrl_text(st.lbl_account, "Gerando código de conexão…");
        unsafe {
            EnableWindow(st.btn_connect as HWND, 0);
        }
        (st.settings.clone(), st.hwnd)
    };
    thread::spawn(move || {
        let started = start_device_pairing(&mut settings_copy);
        let url_to_open = {
            let mut st = state_arc.lock().unwrap();
            st.pair_busy = false;
            st.settings.install_secret_dpapi = settings_copy.install_secret_dpapi;
            match started {
                Ok(session) => {
                    let url = session.verification_url.clone();
                    st.pairing = Some(session);
                    st.status_text = "Aguardando confirmação no navegador…".to_string();
                    Some(url)
                }
                Err(err) => {
                    st.pairing = None;
                    st.status_text = err;
                    None
                }
            }
        };
        if let Some(url) = url_to_open {
            open_url(&url);
        }
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_PAIR_UPDATE, 1, 0);
        }
    });
}

fn trigger_pairing_poll() {
    let state_arc = Arc::clone(app_state());
    let (settings_copy, poll_secret, hwnd_raw) = {
        let mut st = state_arc.lock().unwrap();
        if st.pair_busy {
            return;
        }
        let Some(poll_secret) = st.pairing.as_ref().map(|p| p.poll_secret.clone()) else {
            return;
        };
        st.pair_busy = true;
        (st.settings.clone(), poll_secret, st.hwnd)
    };
    thread::spawn(move || {
        let status = poll_device_pairing(&settings_copy, &poll_secret);
        let done_code: usize = {
            let mut st = state_arc.lock().unwrap();
            st.pair_busy = false;
            match status {
                Ok(PollStatus::Pending) => 0,
                Ok(PollStatus::Approved) => {
                    if let Some(pair) = st.pairing.take() {
                        if st.settings.set_token(&pair.token).is_ok() {
                            let _ = save_settings(&st.settings);
                        }
                    }
                    st.status_text = "Conta conectada! Escolha sua carreira e clique em Salvar.".to_string();
                    2
                }
                Ok(PollStatus::Denied(code)) => {
                    st.pairing = None;
                    st.status_text = if code == "device_trial_used" {
                        "Este computador já usa o plano grátis em outra conta.".to_string()
                    } else {
                        format!("Vínculo recusado ({code}).")
                    };
                    3
                }
                Ok(PollStatus::Expired) => {
                    st.pairing = None;
                    st.status_text = "Código expirado. Clique em Conectar minha conta novamente.".to_string();
                    3
                }
                Err(_) => 0,
            }
        };
        if done_code != 0 {
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_PAIR_UPDATE, done_code, 0);
            }
        }
    });
}

fn browse_save_file(hwnd: HWND) {
    let mut file_buf = vec![0u16; 1024];
    let filter = to_wide("Saves FC 27 (CmMgr*)\0CmMgr*\0Todos os arquivos (*.*)\0*.*\0\0");
    let title = to_wide("Selecione o save do Modo Carreira do EA SPORTS FC 27");
    let init_dir_path = fc27_saves_dir();
    let init_dir = to_wide(&init_dir_path.to_string_lossy());
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrInitialDir = init_dir.as_ptr();
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut ofn) } != 0 {
        let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
        let chosen = String::from_utf16_lossy(&file_buf[..len]);
        let Some(career) = inspect_save(Path::new(&chosen)) else {
            show_message(
                hwnd,
                APP_NAME,
                "Não foi possível ler este arquivo como um save do Modo Carreira do FC 27.",
                true,
            );
            return;
        };
        let mut st = app_state().lock().unwrap();
        st.settings.save = Some(chosen);
        populate_careers_ui(&mut st);
        st.status_text = format!("Selecionado: {}", career.club_name);
        set_ctrl_text(st.lbl_status, &st.status_text);
    }
}

fn handle_save_and_sync(hwnd: HWND) {
    let outcome = {
        let mut st = app_state().lock().unwrap();
        if st.settings.get_token().is_none() {
            Err("Conecte sua conta primeiro clicando em 'Conectar minha conta'.".to_string())
        } else {
            let sel = unsafe { SendMessageW(st.list_careers as HWND, LB_GETCURSEL, 0, 0) };
            if sel < 0 || (sel as usize) >= st.careers.len() {
                Err("Selecione uma carreira da lista (ou clique em Procurar arquivo…).".to_string())
            } else {
                let chosen = st.careers[sel as usize].clone();
                let checked = is_checkbox_checked(st.chk_apply);
                let want_start_menu = is_checkbox_checked(st.chk_start_menu);
                let want_desktop = is_checkbox_checked(st.chk_desktop);
                let packaged = st.packaged;
                st.settings.apply_changes = checked;
                st.settings
                    .bind_career(&chosen.path, chosen.club_id, chosen.save_uid.as_deref());
                st.cache = SyncCache::default();
                if let Err(e) = save_settings(&st.settings) {
                    Err(e)
                } else {
                    st.status_text = format!("Sincronizando {}…", chosen.club_name);
                    set_ctrl_text(st.lbl_status, &st.status_text);
                    Ok((packaged, want_start_menu, want_desktop))
                }
            }
        }
    };
    let (packaged, want_start_menu, want_desktop) = match outcome {
        Ok(opts) => opts,
        Err(msg) => {
            show_message(hwnd, APP_NAME, &msg, true);
            return;
        }
    };
    if !packaged {
        if let Err(warn) = apply_shortcuts(want_start_menu, want_desktop) {
            show_message(hwnd, APP_NAME, &warn, true);
        }
    }
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
    }
    trigger_sync(true);
}

fn show_tray_menu(hwnd: HWND) {
    let status_line = {
        let st = app_state().lock().unwrap();
        st.status_text.clone()
    };
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    let add = |flags: UINT, id: usize, text: &str| {
        let w = to_wide(text);
        unsafe {
            AppendMenuW(menu, flags, id, w.as_ptr());
        }
    };
    add(MF_STRING | MF_GRAYED, 0, &format!("{APP_NAME} · versão instalada {APP_VERSION}"));
    add(MF_STRING | MF_GRAYED, 0, &status_line);
    add(MF_SEPARATOR, 0, "");
    add(MF_STRING, MENU_OPEN_SITE, &format!("Abrir {APP_NAME}"));
    add(MF_STRING, MENU_SYNC_NOW, "Sincronizar agora");
    add(MF_STRING, MENU_CONFIG, "Conectar / Configurar carreira…");
    add(MF_SEPARATOR, 0, "");
    add(MF_STRING, MENU_EXIT, "Sair");

    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
    }
    let cmd = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            ptr::null(),
        )
    } as usize;
    unsafe {
        DestroyMenu(menu);
    }
    match cmd {
        MENU_OPEN_SITE => {
            let url = {
                let st = app_state().lock().unwrap();
                SiteEndpoint::parse(&st.settings.site)
                    .map(|e| e.webapp_url())
                    .unwrap_or_else(|_| format!("{DEFAULT_SITE_URL}webapp"))
            };
            open_url(&url);
        }
        MENU_SYNC_NOW => trigger_sync(true),
        MENU_CONFIG => {
            {
                let mut st = app_state().lock().unwrap();
                populate_careers_ui(&mut st);
                refresh_account_labels(&st);
                if st.settings.get_token().is_some() && st.settings.save.is_some() {
                    refresh_shortcut_checkboxes(&st, false);
                }
                set_ctrl_text(st.lbl_status, &st.status_text);
            }
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
        MENU_EXIT => unsafe {
            DestroyWindow(hwnd);
        },
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC => {
            unsafe {
                SetBkMode(wparam as *mut std::ffi::c_void, TRANSPARENT);
                GetSysColorBrush(COLOR_BTNFACE as i32) as LRESULT
            }
        }
        WM_TRAY_ICON => {
            let event = (lparam as u32) & 0xFFFF;
            if event == WM_RBUTTONUP {
                show_tray_menu(hwnd);
            } else if event == WM_LBUTTONDBLCLK {
                {
                    let mut st = app_state().lock().unwrap();
                    populate_careers_ui(&mut st);
                    refresh_account_labels(&st);
                    if st.settings.get_token().is_some() && st.settings.save.is_some() {
                        refresh_shortcut_checkboxes(&st, false);
                    }
                }
                unsafe {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                CTRL_BTN_CONNECT => trigger_pairing_start(),
                CTRL_BTN_REFRESH => {
                    let mut st = app_state().lock().unwrap();
                    populate_careers_ui(&mut st);
                }
                CTRL_BTN_BROWSE => browse_save_file(hwnd),
                CTRL_BTN_SAVE => handle_save_and_sync(hwnd),
                _ => {}
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_SYNC {
                trigger_sync(false);
            } else if wparam == TIMER_PAIR_POLL {
                trigger_pairing_poll();
            }
            0
        }
        WM_SYNC_UPDATE => {
            let (status, icon) = {
                let st = app_state().lock().unwrap();
                set_ctrl_text(st.lbl_status, &st.status_text);
                (st.status_text.clone(), st.icon as HICON)
            };
            update_tray_tooltip(hwnd, icon, &format!("{APP_NAME} — {status}"), None);
            0
        }
        WM_PAIR_UPDATE => {
            let st = app_state().lock().unwrap();
            unsafe {
                EnableWindow(st.btn_connect as HWND, 1);
            }
            refresh_account_labels(&st);
            set_ctrl_text(st.lbl_status, &st.status_text);
            if wparam == 1 && st.pairing.is_some() {
                unsafe {
                    SetTimer(hwnd, TIMER_PAIR_POLL, 3000, ptr::null());
                }
            } else if wparam == 2 || wparam == 3 {
                unsafe {
                    KillTimer(hwnd, TIMER_PAIR_POLL);
                }
                if wparam == 2 {
                    set_ctrl_text(st.edit_code, "CONECTADO");
                }
            }
            0
        }
        WM_CLOSE => {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_DESTROY => {
            let (icon, f1, f2, f3) = {
                let st = app_state().lock().unwrap();
                (st.icon, st.font_regular, st.font_bold, st.font_code)
            };
            let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            unsafe {
                KillTimer(hwnd, TIMER_SYNC);
                KillTimer(hwnd, TIMER_PAIR_POLL);
                Shell_NotifyIconW(NIM_DELETE, &nid);
                if f1 != 0 {
                    DeleteObject(f1 as *mut _);
                }
                if f2 != 0 {
                    DeleteObject(f2 as *mut _);
                }
                if f3 != 0 {
                    DeleteObject(f3 as *mut _);
                }
                let _ = icon;
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn create_font(height: i32, weight: i32, face: &str) -> HFONT {
    let face_w = to_wide(face);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH,
            face_w.as_ptr(),
        )
    }
}

fn create_ctrl(
    parent: HWND,
    hinst: HINSTANCE,
    class: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    font: HFONT,
) -> HWND {
    let cls_w = to_wide(class);
    let txt_w = to_wide(text);
    let ctrl = unsafe {
        CreateWindowExW(
            ex_style,
            cls_w.as_ptr(),
            txt_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as super::ffi::HMENU,
            hinst,
            ptr::null_mut(),
        )
    };
    if !ctrl.is_null() && !font.is_null() {
        unsafe {
            SendMessageW(ctrl, WM_SETFONT, font as usize, 1);
        }
    }
    ctrl
}

pub fn run_tray_app() -> Result<(), String> {
    let mutex_name = to_wide(&format!("Local\\{APP_ID}.Tray"));
    let mutex = unsafe { CreateMutexW(ptr::null(), 1, mutex_name.as_ptr()) };
    if mutex.is_null() {
        return Err("Não foi possível inicializar a instância do ChatFC27.".to_string());
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }

    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let icon = unsafe {
        LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
    };
    let class_name = to_wide("ChatFC27TrayWindow");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE as i32) },
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: icon,
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return Err("RegisterClassExW falhou.".to_string());
    }

    let win_w = 520;
    let win_h = 532;
    let screen_w = unsafe { GetSystemMetrics(0) };
    let screen_h = unsafe { GetSystemMetrics(1) };
    let win_x = (screen_w - win_w) / 2;
    let win_y = (screen_h - win_h) / 2;
    let title = to_wide(&format!("{APP_NAME} — Conectar ao EA SPORTS FC 27"));

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            win_x,
            win_y,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        )
    };
    if hwnd.is_null() {
        return Err("CreateWindowExW falhou.".to_string());
    }
    if !icon.is_null() {
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, icon as LPARAM);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, icon as LPARAM);
        }
    }

    let font_regular = create_font(-14, FW_NORMAL, "Segoe UI");
    let font_bold = create_font(-15, FW_SEMIBOLD, "Segoe UI");
    let font_code = create_font(-22, FW_BOLD, "Consolas");

    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        &format!("{APP_NAME} — Sincronização do Modo Carreira"),
        SS_LEFT,
        0,
        20,
        16,
        460,
        24,
        0,
        font_bold,
    );
    let lbl_account = create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "1. Conecte sua conta grátis do ChatFC27:",
        SS_LEFT,
        0,
        20,
        48,
        460,
        22,
        CTRL_LBL_ACCOUNT,
        font_regular,
    );
    let btn_connect = create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "Conectar minha conta",
        BS_PUSHBUTTON | WS_TABSTOP,
        0,
        20,
        74,
        190,
        34,
        CTRL_BTN_CONNECT,
        font_regular,
    );
    let edit_code = create_ctrl(
        hwnd,
        hinst,
        "EDIT",
        "----",
        ES_LEFT | ES_AUTOHSCROLL | ES_READONLY | WS_BORDER,
        WS_EX_CLIENTEDGE,
        226,
        74,
        254,
        34,
        CTRL_EDIT_CODE,
        font_code,
    );

    create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "2. Escolha o save da sua carreira:",
        SS_LEFT,
        0,
        20,
        124,
        460,
        22,
        0,
        font_regular,
    );
    let list_careers = create_ctrl(
        hwnd,
        hinst,
        "LISTBOX",
        "",
        LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | WS_BORDER | WS_VSCROLL | WS_TABSTOP,
        WS_EX_CLIENTEDGE,
        20,
        150,
        460,
        125,
        CTRL_LIST_CAREERS,
        font_regular,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "Atualizar lista",
        BS_PUSHBUTTON | WS_TABSTOP,
        0,
        20,
        282,
        130,
        28,
        CTRL_BTN_REFRESH,
        font_regular,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "Procurar arquivo…",
        BS_PUSHBUTTON | WS_TABSTOP,
        0,
        160,
        282,
        150,
        28,
        CTRL_BTN_BROWSE,
        font_regular,
    );

    let packaged = is_packaged_app();
    let chk_apply = create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "Aplicar no save as consequências do chat (sempre com backup .bak)",
        BS_AUTOCHECKBOX | WS_TABSTOP,
        0,
        20,
        322,
        460,
        24,
        CTRL_CHK_APPLY,
        font_regular,
    );
    let chk_start_menu = create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        if packaged {
            "Atalho no Menu Iniciar (gerenciado pela Microsoft Store)"
        } else {
            "Criar atalho no Menu Iniciar"
        },
        BS_AUTOCHECKBOX | WS_TABSTOP,
        0,
        20,
        350,
        460,
        24,
        CTRL_CHK_START_MENU,
        font_regular,
    );
    let chk_desktop = create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        if packaged {
            "Atalho na Área de Trabalho (indisponível no app da Store)"
        } else {
            "Criar atalho na Área de Trabalho"
        },
        BS_AUTOCHECKBOX | WS_TABSTOP,
        0,
        20,
        376,
        460,
        24,
        CTRL_CHK_DESKTOP,
        font_regular,
    );
    create_ctrl(
        hwnd,
        hinst,
        "BUTTON",
        "Salvar e sincronizar",
        BS_DEFPUSHBUTTON | WS_TABSTOP,
        0,
        20,
        412,
        200,
        34,
        CTRL_BTN_SAVE,
        font_bold,
    );
    let lbl_status = create_ctrl(
        hwnd,
        hinst,
        "STATIC",
        "Aguardando configuração.",
        SS_LEFT,
        0,
        20,
        454,
        460,
        24,
        CTRL_LBL_STATUS,
        font_regular,
    );

    let settings = load_settings();
    let needs_setup = settings.get_token().is_none() || settings.save.is_none();
    set_checkbox(chk_apply as usize, settings.apply_changes);

    let init_state = AppState {
        hwnd: hwnd as usize,
        icon: icon as usize,
        font_regular: font_regular as usize,
        font_bold: font_bold as usize,
        font_code: font_code as usize,
        lbl_account: lbl_account as usize,
        btn_connect: btn_connect as usize,
        edit_code: edit_code as usize,
        list_careers: list_careers as usize,
        chk_apply: chk_apply as usize,
        chk_start_menu: chk_start_menu as usize,
        chk_desktop: chk_desktop as usize,
        lbl_status: lbl_status as usize,
        packaged,
        settings,
        careers: Vec::new(),
        pairing: None,
        pair_busy: false,
        sync_busy: false,
        status_text: if needs_setup {
            "Aguardando configuração".to_string()
        } else {
            "Pronto para sincronizar".to_string()
        },
        cache: SyncCache::default(),
    };
    let _ = STATE.set(Arc::new(Mutex::new(init_state)));

    {
        let mut st = app_state().lock().unwrap();
        populate_careers_ui(&mut st);
        refresh_account_labels(&st);
        refresh_shortcut_checkboxes(&st, needs_setup);
        set_ctrl_text(st.lbl_status, &st.status_text);
    }

    // Add tray icon
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO;
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = icon;
    copy_wide_fixed(&mut nid.szTip, &format!("{APP_NAME} — Agente ativo"));
    copy_wide_fixed(&mut nid.szInfoTitle, &format!("{APP_NAME} ativo"));
    copy_wide_fixed(
        &mut nid.szInfo,
        "O agente está rodando perto do relógio. Clique com o botão direito para opções.",
    );
    nid.dwInfoFlags = NIIF_INFO;
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &nid);
        SetTimer(hwnd, TIMER_SYNC, 5000, ptr::null());
    }

    if needs_setup {
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
        }
    } else {
        trigger_sync(true);
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let _ = IsWindowVisible;
    let _ = mutex;
    Ok(())
}
