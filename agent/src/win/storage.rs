use super::crypto::{dpapi_protect, dpapi_unprotect, random_hex, sha256_hex_str};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// The `teste` build talks to the online test site and shares no local state with the released agent.
const TEST_BUILD: bool = cfg!(feature = "teste");
pub const APP_NAME: &str = if TEST_BUILD { "ChatFC27 Testes" } else { "ChatFC27" };
pub const APP_ID: &str = if TEST_BUILD { "ChatFC27-Testes" } else { "ChatFC27" };
pub const DEFAULT_SITE_URL: &str = if TEST_BUILD { "https://teste.chatfc27.com/" } else { "https://chatfc27.com/" };

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSettings {
    #[serde(default = "default_site")]
    pub site: String,
    #[serde(default)]
    pub token_dpapi: Option<String>,
    #[serde(default)]
    pub install_secret_dpapi: Option<String>,
    #[serde(default)]
    pub save: Option<String>,
    #[serde(default)]
    pub team: Option<String>,
    #[serde(default)]
    pub career: Option<String>,
    #[serde(default)]
    pub career_club: Option<String>,
    #[serde(default)]
    pub save_uid: Option<String>,
    #[serde(default = "default_apply_changes")]
    pub apply_changes: bool,
    #[serde(default)]
    pub career_bindings: BTreeMap<String, String>,
}

fn default_site() -> String {
    DEFAULT_SITE_URL.to_string()
}

/// The test agent only reads the save until the user ticks the option.
fn default_apply_changes() -> bool {
    !TEST_BUILD
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            site: default_site(),
            token_dpapi: None,
            install_secret_dpapi: None,
            save: None,
            team: None,
            career: None,
            career_club: None,
            save_uid: None,
            apply_changes: default_apply_changes(),
            career_bindings: BTreeMap::new(),
        }
    }
}

pub fn settings_dir() -> PathBuf {
    let base = env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join(APP_ID)
}

pub fn settings_path() -> PathBuf {
    settings_dir().join("settings-v3.json")
}

pub fn fc27_saves_dir() -> PathBuf {
    let base = env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("EA SPORTS FC 27").join("settings")
}

pub fn documents_bridge_dir() -> Option<PathBuf> {
    let profile = env::var("USERPROFILE").ok()?;
    Some(PathBuf::from(profile).join("Documents").join("ChatFC27"))
}

pub fn load_settings() -> AgentSettings {
    let path = settings_path();
    let mut settings = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AgentSettings>(&raw).ok())
        .unwrap_or_default();
    if let Ok(override_site) = env::var("CHATFC27_SITE_URL") {
        let trimmed = override_site.trim();
        if !trimmed.is_empty() {
            settings.site = trimmed.to_string();
        }
    }
    settings
}

pub fn save_settings(settings: &AgentSettings) -> Result<(), String> {
    let dir = settings_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create settings dir: {e}"))?;
    let path = settings_path();
    let tmp = dir.join(format!("settings-v3.{}.tmp", random_hex(6)?));
    let json = serde_json::to_string_pretty(settings).map_err(|e| format!("serialize settings: {e}"))?;
    fs::write(&tmp, json.as_bytes()).map_err(|e| format!("write temp settings: {e}"))?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("commit settings: {e}")
    })
}

impl AgentSettings {
    pub fn get_token(&self) -> Option<String> {
        if let Ok(env_tok) = env::var("CHATFC27_AGENT_TOKEN") {
            let trimmed = env_tok.trim();
            if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(trimmed.to_lowercase());
            }
        }
        let enc = self.token_dpapi.as_deref()?;
        let plain = dpapi_unprotect(enc).ok()?;
        if plain.len() == 64 && plain.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(plain.to_lowercase())
        } else {
            None
        }
    }

    pub fn set_token(&mut self, token: &str) -> Result<(), String> {
        self.token_dpapi = Some(dpapi_protect(token)?);
        Ok(())
    }

    /// Persistent local installation identifier protected by DPAPI (no registry MachineGuid read).
    pub fn ensure_install_hash(&mut self, site_host: &str) -> Result<String, String> {
        let secret = match self.install_secret_dpapi.as_deref().and_then(|e| dpapi_unprotect(e).ok()) {
            Some(s) if s.len() == 64 => s,
            _ => {
                let fresh = random_hex(32)?;
                self.install_secret_dpapi = Some(dpapi_protect(&fresh)?);
                let _ = save_settings(self);
                fresh
            }
        };
        Ok(sha256_hex_str(&format!("ChatFC27/install/v3|{site_host}|{secret}")))
    }

    pub fn bind_career(&mut self, save_path: &Path, club_id: i64, save_uid: Option<&str>) {
        self.save = Some(save_path.to_string_lossy().into_owned());
        self.team = Some(club_id.to_string());
        self.career_club = Some(club_id.to_string());
        self.save_uid = save_uid.map(str::to_owned);
        if let Some(uid) = save_uid {
            let key = format!("{uid}:{club_id}");
            let career = self
                .career_bindings
                .entry(key.clone())
                .or_insert_with(|| sha256_hex_str(&format!("chatfc27-save:{key}")))
                .clone();
            self.career = Some(career);
        } else {
            let mut raw = save_path.as_os_str().as_encoded_bytes().to_vec();
            raw.extend_from_slice(&club_id.to_le_bytes());
            self.career = Some(chatfc27_core::fc27::save::sha256_hex(&raw));
        }
    }
}
