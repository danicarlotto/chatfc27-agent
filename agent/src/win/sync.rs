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
    pub last_club: String,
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

fn find_latest_matching_save(configured: &Path, save_uid: Option<&str>) -> PathBuf {
    let Some(uid) = save_uid else {
        return configured.to_path_buf();
    };
    let Some(parent) = configured.parent() else {
        return configured.to_path_buf();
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
    for (_, cand) in newer {
        if let Ok(raw) = read_save_verified(&cand)
            && let Ok(save) = SaveFile::parse(&raw)
            && live_context::read(&save).as_deref() == Some(uid)
        {
            return cand;
        }
    }
    configured.to_path_buf()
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

fn sync_documents_live_bridge(
    endpoint: &SiteEndpoint,
    token: &str,
    dev_header: &str,
    snapshot: &Value,
    pending: &Value,
    save_uid: &str,
) {
    let Some(dir) = documents_bridge_dir() else {
        return;
    };
    if !dir.is_dir() {
        return;
    }
    let req_path = dir.join("pending-actions.json");
    let receipt_path = dir.join("live-receipt.json");
    let career = snapshot["career"].as_str().unwrap_or("");
    let revision = snapshot["revision"].as_str().unwrap_or("");
    let club_id = snapshot["club"]["id"].as_i64().unwrap_or(0);
    if career.len() != 64 || revision.len() != 64 || club_id <= 2 {
        return;
    }

    // Consume live receipt if present from chatfc27.lua
    if let Ok(raw) = fs::read_to_string(&receipt_path) {
        if let Ok(receipt) = serde_json::from_str::<Value>(&raw)
            && receipt["version"].as_i64() == Some(1)
            && receipt["save_uid"].as_str() == Some(save_uid)
        {
            let captured_at = receipt["captured_at"].as_i64().unwrap_or(0);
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
                let _ = request(
                    endpoint,
                    "POST",
                    &endpoint.api_path("action=agent_overall"),
                    Some(&payload),
                    Some(token),
                    Some(dev_header),
                );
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
                let _ = request(
                    endpoint,
                    "POST",
                    &endpoint.api_path("action=agent_morale"),
                    Some(&payload),
                    Some(token),
                    Some(dev_header),
                );
            }
        }
        let _ = fs::remove_file(&receipt_path);
    }

    let changes = pending["live_overalls"].as_array().cloned().unwrap_or_default();
    let morale = pending["live_morale"].as_array().cloned().unwrap_or_default();
    if changes.is_empty() && morale.is_empty() {
        let _ = fs::remove_file(&req_path);
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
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
    let tmp = dir.join(format!("pending-actions.{nonce}.tmp"));
    if fs::write(&tmp, payload.to_string().as_bytes()).is_ok() {
        let _ = fs::remove_file(&req_path);
        let _ = fs::rename(&tmp, &req_path);
    }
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

    let active_save = find_latest_matching_save(Path::new(&configured_save), settings.save_uid.as_deref());
    let stamp = file_stamp(&active_save)?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Poll pending consequences when career is configured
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

    let has_pending_save_write = settings.apply_changes
        && !is_fc27_running()
        && (!pending["overall"].is_null() || pending["fire_manager"].as_bool() == Some(true));

    if !force
        && !has_pending_save_write
        && cache.last_stamp == stamp
        && now.saturating_sub(cache.last_sent_at) < 45
    {
        return Ok(SyncOutcome {
            club: cache.last_club.clone(),
            posted: false,
        });
    }

    let raw = read_save_verified(&active_save)?;
    let save = SaveFile::parse(&raw).map_err(|e| e.to_string())?;
    let team_id = settings.team.as_deref().and_then(|t| t.parse::<i64>().ok());
    let existing = match (
        settings.career.as_deref(),
        settings.career_club.as_deref().and_then(|c| c.parse::<i64>().ok()),
    ) {
        (Some(c), Some(club)) => Some((c, club)),
        _ => None,
    };
    let mut snapshot = build_snapshot(&save, team_id, &active_save, existing).map_err(|e| e.to_string())?;
    let mut current_stamp = stamp;

    if settings.apply_changes && !pending.is_null() {
        if let Some(uid) = snapshot["save_uid"].as_str()
            && is_fc27_running()
        {
            sync_documents_live_bridge(&endpoint, &token, &dev_hdr, &snapshot, &pending, uid);
        }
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
            "device_required" => "Computador não reconhecido. Reconecte sua conta.".to_string(),
            other => format!("Erro ao sincronizar ({other})."),
        });
    }

    cache.last_stamp = current_stamp;
    cache.last_revision = revision;
    cache.last_sent_at = now;
    cache.last_club = club_name.clone();
    Ok(SyncOutcome {
        club: club_name,
        posted: true,
    })
}
