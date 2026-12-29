use super::ffi::{
    APPMODEL_ERROR_NO_PACKAGE, BOOL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, DWORD, GUID,
    GetCurrentPackageFullName, HRESULT, HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
    SHGetKnownFolderPath, TRUE, ULONG, WORD, to_wide,
};
use super::storage::APP_NAME;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

// Known folder GUIDs from Windows SDK KnownFolders.h
const FOLDERID_DESKTOP: GUID = GUID {
    data1: 0xB4BF_CC3A,
    data2: 0xDB2C,
    data3: 0x424C,
    data4: [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
};

const FOLDERID_PROGRAMS: GUID = GUID {
    data1: 0xA77F_5D77,
    data2: 0x2E2B,
    data3: 0x44C3,
    data4: [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51],
};

// Shell link COM GUIDs from ShObjIdl_core.h / ShlGuid.h / ObjIdl.h
const CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[repr(C)]
struct IShellLinkW {
    vtbl: *const IShellLinkWVtbl,
}

#[repr(C)]
struct IShellLinkWVtbl {
    query_interface:
        unsafe extern "system" fn(*mut IShellLinkW, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut IShellLinkW) -> ULONG,
    release: unsafe extern "system" fn(*mut IShellLinkW) -> ULONG,
    get_path: unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32, *mut c_void, DWORD) -> HRESULT,
    get_id_list: unsafe extern "system" fn(*mut IShellLinkW, *mut *mut c_void) -> HRESULT,
    set_id_list: unsafe extern "system" fn(*mut IShellLinkW, *const c_void) -> HRESULT,
    get_description: unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32) -> HRESULT,
    set_description: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> HRESULT,
    get_working_directory: unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32) -> HRESULT,
    set_working_directory: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> HRESULT,
    get_arguments: unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32) -> HRESULT,
    set_arguments: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> HRESULT,
    get_hotkey: unsafe extern "system" fn(*mut IShellLinkW, *mut WORD) -> HRESULT,
    set_hotkey: unsafe extern "system" fn(*mut IShellLinkW, WORD) -> HRESULT,
    get_show_cmd: unsafe extern "system" fn(*mut IShellLinkW, *mut i32) -> HRESULT,
    set_show_cmd: unsafe extern "system" fn(*mut IShellLinkW, i32) -> HRESULT,
    get_icon_location:
        unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32, *mut i32) -> HRESULT,
    set_icon_location: unsafe extern "system" fn(*mut IShellLinkW, *const u16, i32) -> HRESULT,
    set_relative_path: unsafe extern "system" fn(*mut IShellLinkW, *const u16, DWORD) -> HRESULT,
    resolve: unsafe extern "system" fn(*mut IShellLinkW, HWND, DWORD) -> HRESULT,
    set_path: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> HRESULT,
}

#[repr(C)]
struct IPersistFile {
    vtbl: *const IPersistFileVtbl,
}

#[repr(C)]
struct IPersistFileVtbl {
    query_interface:
        unsafe extern "system" fn(*mut IPersistFile, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut IPersistFile) -> ULONG,
    release: unsafe extern "system" fn(*mut IPersistFile) -> ULONG,
    get_class_id: unsafe extern "system" fn(*mut IPersistFile, *mut GUID) -> HRESULT,
    is_dirty: unsafe extern "system" fn(*mut IPersistFile) -> HRESULT,
    load: unsafe extern "system" fn(*mut IPersistFile, *const u16, DWORD) -> HRESULT,
    save: unsafe extern "system" fn(*mut IPersistFile, *const u16, BOOL) -> HRESULT,
    save_completed: unsafe extern "system" fn(*mut IPersistFile, *const u16) -> HRESULT,
    get_cur_file: unsafe extern "system" fn(*mut IPersistFile, *mut *mut u16) -> HRESULT,
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { should_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { should_uninit: false })
        } else {
            Err(format!("CoInitializeEx falhou (0x{:08X}).", hr as u32))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

struct ShellLinkGuard(*mut IShellLinkW);

impl Drop for ShellLinkGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ((*(*self.0).vtbl).release)(self.0) };
        }
    }
}

struct PersistFileGuard(*mut IPersistFile);

impl Drop for PersistFileGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ((*(*self.0).vtbl).release)(self.0) };
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutLocation {
    StartMenu,
    Desktop,
}

/// Returns true when running inside a Microsoft Store / MSIX package, where Windows manages
/// Start Menu integration automatically and raw .lnk files to WindowsApps break on updates.
pub fn is_packaged_app() -> bool {
    let mut len: u32 = 0;
    let rc = unsafe { GetCurrentPackageFullName(&mut len, ptr::null_mut()) };
    rc != APPMODEL_ERROR_NO_PACKAGE
}

fn known_folder_path(folder_id: &GUID) -> Result<PathBuf, String> {
    let mut raw: *mut u16 = ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, ptr::null_mut(), &mut raw) };
    if hr < 0 || raw.is_null() {
        return Err(format!("SHGetKnownFolderPath falhou (0x{:08X}).", hr as u32));
    }
    let mut len = 0usize;
    unsafe {
        while *raw.add(len) != 0 {
            len += 1;
        }
    }
    let slice = unsafe { std::slice::from_raw_parts(raw, len) };
    let path = PathBuf::from(String::from_utf16_lossy(slice));
    unsafe { CoTaskMemFree(raw.cast()) };
    Ok(path)
}

pub fn shortcut_path(location: ShortcutLocation) -> Result<PathBuf, String> {
    let folder = match location {
        ShortcutLocation::StartMenu => known_folder_path(&FOLDERID_PROGRAMS)?,
        ShortcutLocation::Desktop => known_folder_path(&FOLDERID_DESKTOP)?,
    };
    Ok(folder.join(format!("{APP_NAME}.lnk")))
}

pub fn shortcut_exists(location: ShortcutLocation) -> bool {
    shortcut_path(location).is_ok_and(|p| p.is_file())
}

fn normalize_win_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = text.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn current_exe_normalized() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Não foi possível localizar o executável: {e}"))?;
    Ok(normalize_win_path(&exe))
}

fn check_hr(hr: HRESULT, step: &str) -> Result<(), String> {
    if hr < 0 {
        Err(format!("{step} falhou (0x{:08X}).", hr as u32))
    } else {
        Ok(())
    }
}

pub fn create_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    description: &str,
) -> Result<(), String> {
    let target = normalize_win_path(target_exe);
    let working_dir = target.parent().unwrap_or_else(|| Path::new(""));
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Não foi possível preparar a pasta do atalho: {e}"))?;
    }

    let _com = ComGuard::init()?;

    let mut sl_raw: *mut c_void = ptr::null_mut();
    check_hr(
        unsafe {
            CoCreateInstance(
                &CLSID_SHELL_LINK,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl_raw,
            )
        },
        "CoCreateInstance(ShellLink)",
    )?;
    let sl = ShellLinkGuard(sl_raw.cast::<IShellLinkW>());

    let target_w = to_wide(&target.to_string_lossy());
    let work_w = to_wide(&working_dir.to_string_lossy());
    let desc_w = to_wide(description);
    let lnk_w = to_wide(&normalize_win_path(lnk_path).to_string_lossy());

    unsafe {
        let vtbl = &*(*sl.0).vtbl;
        check_hr((vtbl.set_path)(sl.0, target_w.as_ptr()), "IShellLinkW::SetPath")?;
        check_hr(
            (vtbl.set_working_directory)(sl.0, work_w.as_ptr()),
            "IShellLinkW::SetWorkingDirectory",
        )?;
        check_hr(
            (vtbl.set_description)(sl.0, desc_w.as_ptr()),
            "IShellLinkW::SetDescription",
        )?;
        check_hr(
            (vtbl.set_icon_location)(sl.0, target_w.as_ptr(), 0),
            "IShellLinkW::SetIconLocation",
        )?;

        let mut pf_raw: *mut c_void = ptr::null_mut();
        check_hr(
            (vtbl.query_interface)(sl.0, &IID_IPERSIST_FILE, &mut pf_raw),
            "QueryInterface(IPersistFile)",
        )?;
        let pf = PersistFileGuard(pf_raw.cast::<IPersistFile>());
        let pf_vtbl = &*(*pf.0).vtbl;
        check_hr(
            (pf_vtbl.save)(pf.0, lnk_w.as_ptr(), TRUE),
            "IPersistFile::Save",
        )?;
    }

    Ok(())
}

pub fn remove_shortcut(lnk_path: &Path) -> Result<(), String> {
    if !lnk_path.exists() {
        return Ok(());
    }
    fs::remove_file(lnk_path).map_err(|e| format!("Não foi possível remover o atalho: {e}"))
}

fn sync_location(location: ShortcutLocation, enabled: bool, target_exe: &Path) -> Result<(), String> {
    let path = shortcut_path(location)?;
    if enabled {
        let desc = format!("{APP_NAME} — Sincronização do Modo Carreira EA SPORTS FC 27");
        create_shortcut(&path, target_exe, &desc)
    } else {
        remove_shortcut(&path)
    }
}

/// Applies the user's Start Menu and Desktop shortcut preferences pointing directly to the
/// currently running executable (zero binary self-copying).
pub fn apply_shortcuts(start_menu: bool, desktop: bool) -> Result<(), String> {
    if is_packaged_app() {
        return Ok(());
    }
    let target_exe = current_exe_normalized()?;
    let mut errors = Vec::new();
    if let Err(e) = sync_location(ShortcutLocation::StartMenu, start_menu, &target_exe) {
        errors.push(format!("Menu Iniciar: {e}"));
    }
    if let Err(e) = sync_location(ShortcutLocation::Desktop, desktop, &target_exe) {
        errors.push(format!("Área de Trabalho: {e}"));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!("Não foi possível atualizar os atalhos ({}).", errors.join(" | ")))
    }
}

#[cfg(test)]
mod tests {
    use super::super::ffi::STGM_READ;
    use super::*;

    fn read_shortcut(lnk_path: &Path) -> Result<(String, String, String, String, i32), String> {
        let _com = ComGuard::init()?;
        let mut sl_raw: *mut c_void = ptr::null_mut();
        check_hr(
            unsafe {
                CoCreateInstance(
                    &CLSID_SHELL_LINK,
                    ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ISHELL_LINK_W,
                    &mut sl_raw,
                )
            },
            "CoCreateInstance",
        )?;
        let sl = ShellLinkGuard(sl_raw.cast::<IShellLinkW>());
        let mut pf_raw: *mut c_void = ptr::null_mut();
        unsafe {
            check_hr(
                ((*(*sl.0).vtbl).query_interface)(sl.0, &IID_IPERSIST_FILE, &mut pf_raw),
                "QueryInterface",
            )?;
        }
        let pf = PersistFileGuard(pf_raw.cast::<IPersistFile>());
        let lnk_w = to_wide(&normalize_win_path(lnk_path).to_string_lossy());
        unsafe {
            check_hr(((*(*pf.0).vtbl).load)(pf.0, lnk_w.as_ptr(), STGM_READ), "Load")?;
        }

        let mut path_buf = vec![0u16; 1024];
        let mut dir_buf = vec![0u16; 1024];
        let mut desc_buf = vec![0u16; 1024];
        let mut icon_buf = vec![0u16; 1024];
        let mut icon_idx: i32 = -1;
        unsafe {
            let vtbl = &*(*sl.0).vtbl;
            check_hr(
                (vtbl.get_path)(sl.0, path_buf.as_mut_ptr(), path_buf.len() as i32, ptr::null_mut(), 0),
                "GetPath",
            )?;
            check_hr(
                (vtbl.get_working_directory)(sl.0, dir_buf.as_mut_ptr(), dir_buf.len() as i32),
                "GetWorkingDirectory",
            )?;
            check_hr(
                (vtbl.get_description)(sl.0, desc_buf.as_mut_ptr(), desc_buf.len() as i32),
                "GetDescription",
            )?;
            check_hr(
                (vtbl.get_icon_location)(
                    sl.0,
                    icon_buf.as_mut_ptr(),
                    icon_buf.len() as i32,
                    &mut icon_idx,
                ),
                "GetIconLocation",
            )?;
        }
        let from_z = |buf: &[u16]| {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..len])
        };
        Ok((
            from_z(&path_buf),
            from_z(&dir_buf),
            from_z(&desc_buf),
            from_z(&icon_buf),
            icon_idx,
        ))
    }

    #[test]
    fn creates_reads_and_removes_lnk_without_copying_binary() {
        let exe = current_exe_normalized().unwrap();
        let temp_dir = std::env::temp_dir().join(format!("chatfc27-lnk-test-{}", std::process::id()));
        let lnk = temp_dir.join("ChatFC27-Test.lnk");
        let desc = "ChatFC27 — Teste de atalho";

        create_shortcut(&lnk, &exe, desc).unwrap();
        assert!(lnk.is_file());

        let (target, work_dir, read_desc, icon_path, icon_idx) = read_shortcut(&lnk).unwrap();
        assert!(target.eq_ignore_ascii_case(&exe.to_string_lossy()));
        assert!(work_dir.eq_ignore_ascii_case(&exe.parent().unwrap().to_string_lossy()));
        assert_eq!(read_desc, desc);
        assert!(icon_path.eq_ignore_ascii_case(&exe.to_string_lossy()));
        assert_eq!(icon_idx, 0);

        remove_shortcut(&lnk).unwrap();
        assert!(!lnk.exists());
        // Removing a non-existent shortcut is idempotent
        remove_shortcut(&lnk).unwrap();
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn resolves_known_folders_and_detects_unpacked_process() {
        assert!(!is_packaged_app());
        let desktop = shortcut_path(ShortcutLocation::Desktop).unwrap();
        let start = shortcut_path(ShortcutLocation::StartMenu).unwrap();
        assert!(desktop.ends_with(format!("{APP_NAME}.lnk")));
        assert!(start.ends_with(format!("{APP_NAME}.lnk")));
        assert!(desktop.parent().unwrap().is_dir());
        assert!(start.parent().unwrap().is_dir());
    }

    #[test]
    fn normalizes_extended_win32_paths() {
        assert_eq!(
            normalize_win_path(Path::new(r"\\?\C:\Users\Test\ChatFC27.exe")),
            PathBuf::from(r"C:\Users\Test\ChatFC27.exe")
        );
        assert_eq!(
            normalize_win_path(Path::new(r"\\?\UNC\server\share\ChatFC27.exe")),
            PathBuf::from(r"\\server\share\ChatFC27.exe")
        );
    }
}
