use crate::build_snapshot;
use crate::fc27::save::SaveFile;
use serde_json::json;
use std::alloc::{Layout, alloc as std_alloc, dealloc as std_dealloc};
use std::path::Path;
use std::slice;

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 1) else {
        return std::ptr::null_mut();
    };
    unsafe { std_alloc(layout) }
}

#[unsafe(no_mangle)]
pub extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 1) {
        unsafe { std_dealloc(ptr, layout) };
    }
}

/// Parses an EA SPORTS FC 27 Manager Career save buffer completely locally in WebAssembly.
/// Returns a packed u64: high 32 bits = pointer to UTF-8 JSON result, low 32 bits = byte length.
/// Caller frees the returned buffer via `dealloc(ptr, len)`.
#[unsafe(no_mangle)]
pub extern "C" fn parse_save_snapshot(
    save_ptr: *const u8,
    save_len: usize,
    name_ptr: *const u8,
    name_len: usize,
) -> u64 {
    let raw = if save_ptr.is_null() || save_len == 0 {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(save_ptr, save_len) }
    };
    let name_bytes = if name_ptr.is_null() || name_len == 0 {
        b"CmMgrBrowser".as_slice()
    } else {
        unsafe { slice::from_raw_parts(name_ptr, name_len) }
    };
    let name_str = std::str::from_utf8(name_bytes).unwrap_or("CmMgrBrowser");

    let out_json = match SaveFile::parse(raw)
        .and_then(|save| build_snapshot(&save, None, Path::new(name_str), None))
    {
        Ok(snapshot) => json!({ "ok": true, "snapshot": snapshot }).to_string(),
        Err(err) => json!({ "ok": false, "error": err.to_string() }).to_string(),
    };

    let bytes = out_json.into_bytes();
    let len = bytes.len();
    let out_ptr = alloc(len);
    if out_ptr.is_null() {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, len);
    }
    ((out_ptr as usize as u64) << 32) | (len as u64)
}
