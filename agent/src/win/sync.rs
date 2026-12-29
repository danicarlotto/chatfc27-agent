use super::crypto::{base64_encode, random_hex, sha256_hex_str};
use super::ffi::{
    CloseHandle, CreateToolhelp32Snapshot, INVALID_HANDLE_VALUE, PROCESSENTRY32W, Process32FirstW,
    Process32NextW, TH32CS_SNAPPROCESS,
};
use super::http::{SiteEndpoint, request};
use super::storage::{AgentSettings, documents_bridge_dir, fc27_saves_dir};
use chatfc27_core::build_snapshot;
use chatfc27_core::fc27::live_context;
use chatfc27_core::fc27::save::{SaveFile, sha256_hex};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct DetectedCareer {
    pub path: PathBuf,
    pub file_name: String,
    pub club_name: String,
    pub club_id: i64,
    pub league: String,
    pub save_uid: Option<String>,
}

impl DetectedCareer {
    pub fn display_label(&self) -> String {
        if self.league.is_empty() {
            format!("{} ({})", self.club_name, self.file_name)
        } else {
            format!("{} — {} ({})", self.club_name, self.league, self.file_name)
        }
    }
}

#[derive(Debug, Clone)]
pub struct PairingSession {
    pub token: String,
    pub poll_secret: String,
    pub user_code: String,
    pub verification_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollStatus {
    Pending,
    Approved,
    Denied(String),
    Expired,
}

#[derive(Debug, Default, Clone)]
pub struct SyncCache {
    pub last_stamp: String,
    pub last_revision: String,
    pub last_sent_at: u64,
    pub last_save_modified: u64,
    pub last_club: String,
    pub last_pending_sig: String,
    pub last_pending_at: u64,
    pub last_targets_sig: String,
}

#[derive(Debug, Clone)]
pub struct SyncOutcome {
    pub club: String,
    pub posted: bool,
}

pub fn read_save_verified(path: &Path) -> Result<Vec<u8>, String> {
    const MAX_BYTES: u64 = 128 * 1024 * 1024;
    let file = File::open(path).map_err(|e| format!("Não foi possível abrir o save: {e}"))?;
    let before = file.metadata().map_err(|e| format!("Metadados indisponíveis: {e}"))?;
    if !before.is_file() || before.len() > MAX_BYTES {
        return Err("Arquivo inválido ou maior que 128 MB.".to_string());
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&file)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Falha ao ler save: {e}"))?;
    let after = file.metadata().map_err(|e| format!("Metadados indisponíveis: {e}"))?;
    if bytes.len() as u64 != before.len()
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
    {
        return Err("O save mudou durante a leitura. Tentaremos novamente.".to_string());
    }
    Ok(bytes)
}

pub fn inspect_save(path: &Path) -> Option<DetectedCareer> {
    let raw = read_save_verified(path).ok()?;
    let save = SaveFile::parse(&raw).ok()?;
    let snap = build_snapshot(&save, None, path, None).ok()?;
    let club_name = snap["club"]["name"].as_str()?.to_string();
    let club_id = snap["club"]["id"].as_i64()?;
    let league = snap["standing"]["league_name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let save_uid = live_context::read(&save);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("save")
        .to_string();
    Some(DetectedCareer {
        path: path.to_path_buf(),
        file_name,
        club_name,
        club_id,
        league,
        save_uid,
    })
}

pub fn detect_careers(extra_save: Option<&str>) -> Vec<DetectedCareer> {
    let dir = fc27_saves_dir();
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("CmMgr") || name.contains('.') {
                continue;
            }
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                let modified = meta.modified().unwrap_or(UNIX_EPOCH);
                files.push((modified, path));
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    if let Some(extra) = extra_save {
        let p = PathBuf::from(extra);
        if p.is_file() && !files.iter().any(|(_, existing)| existing == &p) {
            files.push((UNIX_EPOCH, p));
        }
    }
    let mut careers = Vec::new();
    for (_, path) in files.into_iter().take(20) {
        if let Some(item) = inspect_save(&path) {
            careers.push(item);
        }
    }
    careers
}

pub fn is_fc27_running() -> bool {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return false;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
        loop {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case("FC27.exe") {
                found = true;
                break;
            }
            if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    unsafe {
        CloseHandle(snap);
    }
    found
}

fn device_header(install_hash: &str) -> String {
    let payload = json!({ "install": install_hash }).to_string();
    base64_encode(payload.as_bytes())
}

pub fn start_device_pairing(settings: &mut AgentSettings) -> Result<PairingSession, String> {
    let endpoint = SiteEndpoint::parse(&settings.site)?;
    let install_hash = settings.ensure_install_hash(&endpoint.host)?;
    let token = random_hex(32)?;
    let poll_secret = random_hex(32)?;
    let body = json!({
        "agent_digest": sha256_hex_str(&token),
        "poll_digest": sha256_hex_str(&poll_secret),
        "device": { "install": install_hash }
    })
    .to_string();
    let resp = request(
        &endpoint,
        "POST",
        &endpoint.api_path("action=agent_device_start"),
        Some(&body),
        None,
        None,
    )?;
    if resp.status != 200 {
        return Err(format!("Não foi possível iniciar o vínculo (HTTP {}).", resp.status));
    }
    let val: Value = serde_json::from_str(&resp.body).map_err(|_| "Resposta inválida do servidor.".to_string())?;
    let user_code = val["user_code"]
        .as_str()
        .ok_or_else(|| "Código de vínculo ausente.".to_string())?
        .to_string();
    let verification_url = val["verification_url"]
        .as_str()
        .ok_or_else(|| "URL de confirmação ausente.".to_string())?
        .to_string();
    Ok(PairingSession {
        token,
        poll_secret,
        user_code,
        verification_url,
    })
}

pub fn poll_device_pairing(settings: &AgentSettings, poll_secret: &str) -> Result<PollStatus, String> {
    let endpoint = SiteEndpoint::parse(&settings.site)?;
    let body = json!({ "poll_secret": poll_secret }).to_string();
    let resp = request(
        &endpoint,
        "POST",
        &endpoint.api_path("action=agent_device_poll"),
        Some(&body),
        None,
        None,
    )?;
    if resp.status != 200 {
        return Err(format!("Falha ao consultar vínculo (HTTP {}).", resp.status));
    }
    let val: Value = serde_json::from_str(&resp.body).map_err(|_| "Resposta inválida.".to_string())?;
    match val["status"].as_str().unwrap_or("expired") {
        "pending" => Ok(PollStatus::Pending),
        "approved" => Ok(PollStatus::Approved),
        "denied" => Ok(PollStatus::Denied(
            val["error"].as_str().unwrap_or("device_trial_used").to_string(),
        )),
        _ => Ok(PollStatus::Expired),
    }
}

/// How long a newer save that cannot be read yet, or an older one that takes its place, is put down to FC 27 still saving.
const SAVE_SETTLE_SECONDS: u64 = 120;
const SAVE_IN_PROGRESS: &str = "O jogo ainda está gravando o save. Tentaremos novamente.";

fn modified_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Fails while a save newer than the configured one is still being written, so an older file never stands in for it.
fn find_latest_matching_save(configured: &Path, save_uid: Option<&str>, now: u64) -> Result<PathBuf, String> {
    let Some(uid) = save_uid else {
        return Ok(configured.to_path_buf());
    };
    let Some(parent) = configured.parent() else {
        return Ok(configured.to_path_buf());
    };
    let configured_mtime = fs::metadata(configured)
        .and_then(|m| m.modified())
        .unwrap_or(UNIX_EPOCH);
    let mut newer: Vec<(SystemTime, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(parent) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("CmMgr") || name.contains('.') {
                continue;
            }
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
                if mtime > configured_mtime {
                    newer.push((mtime, p));
                }
            }
        }
    }
    newer.sort_by(|a, b| b.0.cmp(&a.0));
    for (mtime, cand) in newer {
        match read_save_verified(&cand).and_then(|raw| SaveFile::parse(&raw).map_err(|e| e.to_string())) {
            Ok(save) if live_context::read(&save).as_deref() == Some(uid) => return Ok(cand),
            Ok(_) => {}
            Err(_) if now.saturating_sub(modified_secs(mtime)) < SAVE_SETTLE_SECONDS => {
                return Err(SAVE_IN_PROGRESS.to_string());
            }
            Err(_) => {}
        }
    }
    Ok(configured.to_path_buf())
}

fn file_stamp(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|_| "O arquivo do save não foi encontrado.".to_string())?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Ok(format!("{}:{}:{}", path.display(), mtime, meta.len()))
}

fn apply_saved_overall_change(
    save_path: &Path,
    base_revision: &str,
    club_id: i64,
    change: &Value,
) -> Result<bool, String> {
    if is_fc27_running() {
        return Ok(false);
    }
    if change["revision"].as_str() != Some(base_revision) {
        return Ok(false);
    }
    let Some(player_id) = change["player_id"].as_i64() else {
        return Ok(false);
    };
    let Some(current) = change["current"].as_i64() else {
        return Ok(false);
    };
    let Some(target) = change["target"].as_i64() else {
        return Ok(false);
    };
    if !(40..=99).contains(&current) || !(40..=99).contains(&target) {
        return Ok(false);
    }
    let raw = read_save_verified(save_path)?;
    if sha256_hex(&raw) != base_revision || is_fc27_running() {
        return Ok(false);
    }
    let save = SaveFile::parse(&raw).map_err(|e| e.to_string())?;
    let patched = save
        .patch_overall(club_id, player_id, current, target)
        .map_err(|e| e.to_string())?;
    let suffix = random_hex(6)?;
    let parent = save_path.parent().unwrap_or_else(|| Path::new("."));
    let staged = parent.join(format!(".chatfc27-overall-{suffix}.tmp"));
    let backup = parent.join(format!(".chatfc27-before-overall-{suffix}.bak"));

    let write_res = (|| -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
            .map_err(|e| e.to_string())?;
        f.write_all(&patched).and_then(|()| f.sync_all()).map_err(|e| e.to_string())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }
    if is_fc27_running() {
        let _ = fs::remove_file(&staged);
        return Ok(false);
    }
    fs::copy(save_path, &backup).map_err(|e| {
        let _ = fs::remove_file(&staged);
        format!("Backup falhou: {e}")
    })?;
    if let Err(e) = fs::rename(&staged, save_path) {
        let _ = fs::copy(&staged, save_path);
        let _ = fs::remove_file(&staged);
        if sha256_hex(&fs::read(save_path).unwrap_or_default()) != sha256_hex(&patched) {
            return Err(format!("Falha ao substituir save: {e}"));
        }
    }
    Ok(true)
}

fn apply_fire_manager(save_path: &Path) -> Result<bool, String> {
    if is_fc27_running() {
        return Ok(false);
    }
    let marker = PathBuf::from(format!("{}.fired", save_path.display()));
    if marker.exists() {
        return Ok(false);
    }
    let raw = read_save_verified(save_path)?;
    let save = SaveFile::parse(&raw).map_err(|e| e.to_string())?;
    let (patched, _) = save.patch_fire_manager().map_err(|e| e.to_string())?;
    let backup = PathBuf::from(format!("{}.pre-fire.bak", save_path.display()));
    fs::copy(save_path, &backup).map_err(|e| format!("Backup pré-demissão falhou: {e}"))?;
    fs::write(save_path, &patched).map_err(|e| format!("Gravação de demissão falhou: {e}"))?;
    let _ = fs::write(&marker, "fired");
    Ok(true)
}

fn write_bridge_json_atomic(dir: &Path, filename: &str, payload: &Value) -> bool {
    let Ok(nonce) = random_hex(8) else {
        return false;
    };
    let dest = dir.join(filename);
    let tmp = dir.join(format!("{filename}.{nonce}.tmp"));
    if fs::write(&tmp, payload.to_string().as_bytes()).is_ok() {
        let _ = fs::remove_file(&dest);
        if fs::rename(&tmp, &dest).is_ok() {
            return true;
        }
        let _ = fs::remove_file(&tmp);
    }
    false
}

fn sync_documents_live_bridge(
    endpoint: &SiteEndpoint,
    token: &str,
    dev_header: &str,
    career: &str,
    revision: &str,
    club_id: i64,
    pending: &Value,
    save_uid: &str,
    cache: &mut SyncCache,
) {
    let Some(dir) = documents_bridge_dir() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    if career.len() != 64 || revision.len() != 64 || club_id <= 2 || save_uid.len() != 31 {
        return;
    }

    // Yield if a different career is currently open in FC 27.
    let state_path = dir.join("career-state.json");
    if let Ok(state_raw) = fs::read_to_string(&state_path)
        && let Ok(state_val) = serde_json::from_str::<Value>(&state_raw)
        && let Some(active_uid) = state_val["save_uid"].as_str()
        && active_uid.len() == 31
        && active_uid != save_uid
    {
        return;
    }

    let req_path = dir.join("pending-actions.json");
    let receipt_path = dir.join("live-receipt.json");
    let targets_path = dir.join("morale-targets.json");

    // Consume live receipt if present from chatfc27.lua
    if let Ok(raw) = fs::read_to_string(&receipt_path) {
        let mut remove_receipt = true;
        let mut delivered_receipt = false;
        if let Ok(receipt) = serde_json::from_str::<Value>(&raw) {
            if let Some(r_uid) = receipt["save_uid"].as_str()
                && r_uid.len() == 31
                && r_uid != save_uid
            {
                remove_receipt = false;
            } else if receipt["version"].as_i64() == Some(1)
                && receipt["save_uid"].as_str() == Some(save_uid)
            {
                let captured_at = receipt["captured_at"].as_i64().unwrap_or(0);
                let mut transient_failure = false;
                if let Some(players) = receipt["players"].as_array()
                    && !players.is_empty()
                {
                    let payload = json!({
                        "career": career,
                        "revision": revision,
                        "captured_at": captured_at,
                        "players": players
                    })
                    .to_string();
                    match request(
                        endpoint,
                        "POST",
                        &endpoint.api_path("action=agent_overall"),
                        Some(&payload),
                        Some(token),
                        Some(dev_header),
                    ) {
                        Ok(r) if r.status < 500 => delivered_receipt = true,
                        _ => transient_failure = true,
                    }
                }
                if let Some(morale) = receipt["morale"].as_array()
                    && !morale.is_empty()
                {
                    let payload = json!({
                        "career": career,
                        "revision": revision,
                        "captured_at": captured_at,
                        "players": morale
                    })
                    .to_string();
                    match request(
                        endpoint,
                        "POST",
                        &endpoint.api_path("action=agent_morale"),
                        Some(&payload),
                        Some(token),
                        Some(dev_header),
                    ) {
                        Ok(r) if r.status < 500 => delivered_receipt = true,
                        _ => transient_failure = true,
                    }
                }
                if transient_failure {
                    remove_receipt = false;
                } else {
                    cache.last_pending_sig.clear();
                    cache.last_pending_at = 0;
                }
            }
        }
        if remove_receipt {
            let _ = fs::remove_file(&receipt_path);
        }
        if delivered_receipt {
            // Wait for the next poll so we do not re-emit pending-actions.json from stale pre-receipt data.
            return;
        }
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Keep persistent squad morale targets synced so FC 27 does not drift back on day/match events.
    let morale_targets = pending["morale_targets"].as_array().cloned().unwrap_or_default();
    if morale_targets.is_empty() {
        if !cache.last_targets_sig.is_empty() || targets_path.is_file() {
            let _ = fs::remove_file(&targets_path);
            cache.last_targets_sig.clear();
        }
    } else {
        let targets_sig = json!({
            "career": career,
            "uid": save_uid,
            "team": club_id - 2,
            "players": morale_targets,
        })
        .to_string();
        if targets_sig != cache.last_targets_sig || !targets_path.is_file() {
            let targets_payload = json!({
                "version": 1,
                "career": career,
                "team": club_id - 2,
                "save_uid": save_uid,
                "updated_at": now,
                "players": morale_targets,
            });
            if write_bridge_json_atomic(&dir, "morale-targets.json", &targets_payload) {
                cache.last_targets_sig = targets_sig;
            }
        }
    }

    let changes = pending["live_overalls"].as_array().cloned().unwrap_or_default();
    let morale = pending["live_morale"].as_array().cloned().unwrap_or_default();
    if changes.is_empty() && morale.is_empty() {
        if !cache.last_pending_sig.is_empty() || req_path.is_file() {
            let _ = fs::remove_file(&req_path);
            cache.last_pending_sig.clear();
            cache.last_pending_at = 0;
        }
        return;
    }
    let pending_sig = json!({
        "revision": revision,
        "changes": changes,
        "morale": morale,
    })
    .to_string();
    if pending_sig == cache.last_pending_sig
        && now.saturating_sub(cache.last_pending_at) < 60
        && req_path.is_file()
    {
        return;
    }
    let Ok(nonce) = random_hex(16) else {
        return;
    };
    let payload = json!({
        "version": 1,
        "nonce": nonce,
        "career": career,
        "revision": revision,
        "requested_at": now,
        "team": club_id - 2,
        "save_uid": save_uid,
        "changes": changes,
        "morale": morale
    });
    if write_bridge_json_atomic(&dir, "pending-actions.json", &payload) {
        cache.last_pending_sig = pending_sig;
        cache.last_pending_at = now;
    }
}

fn pending_sync_request_id(pending: &Value) -> Option<&str> {
    let req = pending.get("request")?;
    if req.get("status").and_then(Value::as_str) != Some("pending") {
        return None;
    }
    let id = req.get("id").and_then(Value::as_str)?;
    if id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Some(id)
    } else {
        None
    }
}

fn attach_sync_request(snapshot: &mut Value, request_id: Option<&str>) {
    if let Some(req_id) = request_id
        && let Some(obj) = snapshot.as_object_mut()
    {
        obj.insert("sync_request".to_string(), json!(req_id));
        obj.insert("sync_source".to_string(), json!("save"));
    }
}

fn report_sync_request_error(
    endpoint: &SiteEndpoint,
    token: &str,
    dev_header: &str,
    career: Option<&str>,
    request_id: Option<&str>,
    detail: &str,
    stage: &str,
) {
    let (Some(career), Some(req_id)) = (career, request_id) else {
        return;
    };
    if career.len() != 64 {
        return;
    }
    let body = json!({
        "career": career,
        "sync_request": req_id,
        "source": "error",
        "detail": detail,
        "diagnostic_stage": stage,
        "agent_version": env!("CARGO_PKG_VERSION"),
    })
    .to_string();
    let _ = request(
        endpoint,
        "POST",
        &endpoint.api_path("action=agent_result"),
        Some(&body),
        Some(token),
        Some(dev_header),
    );
}

pub fn sync_once(
    settings: &mut AgentSettings,
    cache: &mut SyncCache,
    force: bool,
) -> Result<SyncOutcome, String> {
    let token = settings
        .get_token()
        .ok_or_else(|| "Conecte sua conta do ChatFC27 primeiro.".to_string())?;
    let configured_save = settings
        .save
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Selecione o save da sua carreira.".to_string())?
        .to_string();
    let endpoint = SiteEndpoint::parse(&settings.site)?;
    let install_hash = settings.ensure_install_hash(&endpoint.host)?;
    let dev_hdr = device_header(&install_hash);

    // Poll pending sync requests and consequences when career is configured
    let mut pending = Value::Null;
    if let Some(career) = settings.career.as_deref() {
        let query = format!("action=agent_pending&career={career}");
        if let Ok(resp) = request(&endpoint, "GET", &endpoint.api_path(&query), None, Some(&token), Some(&dev_hdr))
            && resp.status == 200
            && let Ok(val) = serde_json::from_str::<Value>(&resp.body)
        {
            pending = val;
        }
    }
    let pending_request_id = pending_sync_request_id(&pending).map(str::to_string);

    let now = modified_secs(SystemTime::now());
    let active_save = match find_latest_matching_save(Path::new(&configured_save), settings.save_uid.as_deref(), now) {
        Ok(path) => path,
        Err(err) => {
            if err != SAVE_IN_PROGRESS {
                report_sync_request_error(
                    &endpoint,
                    &token,
                    &dev_hdr,
                    settings.career.as_deref(),
                    pending_request_id.as_deref(),
                    "read_failed",
                    "save",
                );
            }
            return Err(err);
        }
    };
    let stamp = match file_stamp(&active_save) {
        Ok(s) => s,
        Err(err) => {
            report_sync_request_error(
                &endpoint,
                &token,
                &dev_hdr,
                settings.career.as_deref(),
                pending_request_id.as_deref(),
                "read_failed",
                "save",
            );
            return Err(err);
        }
    };
    let save_modified = fs::metadata(&active_save).and_then(|m| m.modified()).map(modified_secs).unwrap_or(0);
    // The save sent last vanished moments ago: FC 27 is replacing it.
    if save_modified < cache.last_save_modified && now.saturating_sub(cache.last_sent_at) < SAVE_SETTLE_SECONDS {
        return Err(SAVE_IN_PROGRESS.to_string());
    }

    let running = is_fc27_running();
    if settings.apply_changes
        && !pending.is_null()
        && running
        && cache.last_revision.len() == 64
        && let (Some(career), Some(uid), Some(club_id)) = (
            settings.career.as_deref(),
            settings.save_uid.as_deref(),
            settings.career_club.as_deref().and_then(|c| c.parse::<i64>().ok()),
        )
    {
        let rev_snapshot = cache.last_revision.clone();
        sync_documents_live_bridge(
            &endpoint,
            &token,
            &dev_hdr,
            career,
            &rev_snapshot,
            club_id,
            &pending,
            uid,
            cache,
        );
    }

    let has_pending_save_write = settings.apply_changes
        && !running
        && (!pending["overall"].is_null() || pending["fire_manager"].as_bool() == Some(true));

    if !force
        && pending_request_id.is_none()
        && !has_pending_save_write
        && cache.last_stamp == stamp
        && now.saturating_sub(cache.last_sent_at) < 45
    {
        return Ok(SyncOutcome {
            club: cache.last_club.clone(),
            posted: false,
        });
    }

    let raw = match read_save_verified(&active_save) {
        Ok(bytes) => bytes,
        Err(err) => {
            report_sync_request_error(
                &endpoint,
                &token,
                &dev_hdr,
                settings.career.as_deref(),
                pending_request_id.as_deref(),
                "read_failed",
                "save",
            );
            return Err(err);
        }
    };
    let save = match SaveFile::parse(&raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            report_sync_request_error(
                &endpoint,
                &token,
                &dev_hdr,
                settings.career.as_deref(),
                pending_request_id.as_deref(),
                "read_failed",
                "save",
            );
            return Err(err.to_string());
        }
    };
    let team_id = settings.team.as_deref().and_then(|t| t.parse::<i64>().ok());
    let existing = match (
        settings.career.as_deref(),
        settings.career_club.as_deref().and_then(|c| c.parse::<i64>().ok()),
    ) {
        (Some(c), Some(club)) => Some((c, club)),
        _ => None,
    };
    let mut snapshot = match build_snapshot(&save, team_id, &active_save, existing) {
        Ok(snap) => snap,
        Err(err) => {
            report_sync_request_error(
                &endpoint,
                &token,
                &dev_hdr,
                settings.career.as_deref(),
                pending_request_id.as_deref(),
                "read_failed",
                "save",
            );
            return Err(err.to_string());
        }
    };
    let mut current_stamp = stamp;

    if settings.apply_changes && !pending.is_null() {
        let mut modified = false;
        if pending["fire_manager"].as_bool() == Some(true)
            && apply_fire_manager(&active_save).unwrap_or(false)
        {
            modified = true;
        }
        if !pending["overall"].is_null() {
            let rev = snapshot["revision"].as_str().unwrap_or("").to_string();
            let cid = snapshot["club"]["id"].as_i64().unwrap_or(0);
            if apply_saved_overall_change(&active_save, &rev, cid, &pending["overall"]).unwrap_or(false) {
                modified = true;
            }
        }
        if modified {
            let new_raw = read_save_verified(&active_save)?;
            let new_save = SaveFile::parse(&new_raw).map_err(|e| e.to_string())?;
            snapshot = build_snapshot(&new_save, team_id, &active_save, existing).map_err(|e| e.to_string())?;
            current_stamp = file_stamp(&active_save)?;
        }
    }

    let club_name = snapshot["club"]["name"]
        .as_str()
        .unwrap_or("Clube")
        .to_string();
    let revision = snapshot["revision"].as_str().unwrap_or("").to_string();
    attach_sync_request(&mut snapshot, pending_request_id.as_deref());
    let body = snapshot.to_string();
    let resp = request(
        &endpoint,
        "POST",
        &endpoint.api_path("action=sync"),
        Some(&body),
        Some(&token),
        Some(&dev_hdr),
    )?;
    if resp.status != 200 {
        let err_code = serde_json::from_str::<Value>(&resp.body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("HTTP {}", resp.status));
        return Err(match err_code.as_str() {
            "unauthorized" => "Sessão expirada. Reconecte sua conta no botão Configurar.".to_string(),
            "subscription_required" => "Acesso expirado. Confira sua conta no site.".to_string(),
            "career_free_used" => "Esta carreira já usa o plano grátis em outra conta.".to_string(),
            "older_save" => SAVE_IN_PROGRESS.to_string(),
            "device_required" => "Computador não reconhecido. Reconecte sua conta.".to_string(),
            other => format!("Erro ao sincronizar ({other})."),
        });
    }

    cache.last_stamp = current_stamp;
    cache.last_revision = revision.clone();
    cache.last_sent_at = now;
    cache.last_save_modified = fs::metadata(&active_save).and_then(|m| m.modified()).map(modified_secs).unwrap_or(save_modified);
    cache.last_club = club_name.clone();

    // Refresh pending consequences after POST sync so new satisfaction/morale targets reach FC 27 immediately.
    if settings.apply_changes && is_fc27_running() {
        let career_str = snapshot["career"].as_str().unwrap_or("");
        let cid = snapshot["club"]["id"].as_i64().unwrap_or(0);
        if let Some(uid) = snapshot["save_uid"].as_str()
            && career_str.len() == 64
        {
            let query = format!("action=agent_pending&career={career_str}");
            if let Ok(p_resp) = request(&endpoint, "GET", &endpoint.api_path(&query), None, Some(&token), Some(&dev_hdr))
                && p_resp.status == 200
                && let Ok(fresh_pending) = serde_json::from_str::<Value>(&p_resp.body)
            {
                sync_documents_live_bridge(
                    &endpoint,
                    &token,
                    &dev_hdr,
                    career_str,
                    &revision,
                    cid,
                    &fresh_pending,
                    uid,
                    cache,
                );
            }
        }
    }

    Ok(SyncOutcome {
        club: club_name,
        posted: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_valid_pending_sync_request_id() {
        let valid_id = "0123456789abcdef0123456789abcdef";
        let ok = json!({ "request": { "id": valid_id, "status": "pending" } });
        assert_eq!(pending_sync_request_id(&ok), Some(valid_id));

        let done = json!({ "request": { "id": valid_id, "status": "save" } });
        assert_eq!(pending_sync_request_id(&done), None);

        let upper = json!({ "request": { "id": "0123456789ABCDEF0123456789abcdef", "status": "pending" } });
        assert_eq!(pending_sync_request_id(&upper), None);

        let short = json!({ "request": { "id": "012345", "status": "pending" } });
        assert_eq!(pending_sync_request_id(&short), None);

        assert_eq!(pending_sync_request_id(&json!({})), None);
    }

    #[test]
    fn attaches_sync_request_only_when_present() {
        let mut snap = json!({ "career": "abc", "club": { "id": 97 } });
        attach_sync_request(&mut snap, None);
        assert!(snap.get("sync_request").is_none());
        assert!(snap.get("sync_source").is_none());

        let valid_id = "fedcba9876543210fedcba9876543210";
        attach_sync_request(&mut snap, Some(valid_id));
        assert_eq!(snap["sync_request"].as_str(), Some(valid_id));
        assert_eq!(snap["sync_source"].as_str(), Some("save"));
    }
}
