#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

use chatfc27_core::build_snapshot;
use chatfc27_core::fc27;
use chatfc27_core::fc27::save::{SaveFile, sha256_hex, verify_save_copies};
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

fn read_save(path: &Path) -> std::io::Result<Vec<u8>> {
    const MAX_BYTES: u64 = 128 * 1024 * 1024;
    let file = File::open(path)?;
    let before = file.metadata()?;
    if !before.is_file() || before.len() > MAX_BYTES {
        return Err(std::io::Error::other(
            "Arquivo inválido ou maior que 128 MB.",
        ));
    }
    let mut bytes = Vec::new();
    (&file).take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    if bytes.len() as u64 != before.len()
        || before.len() != after.len()
        || before.modified()? != after.modified()?
    {
        return Err(std::io::Error::other(
            "O arquivo mudou durante a leitura. Tente novamente.",
        ));
    }
    Ok(bytes)
}

fn run_cli(args: &[String]) -> Result<(), Box<dyn Error>> {
    #[cfg(windows)]
    unsafe {
        let _ = win::ffi::AttachConsole(win::ffi::ATTACH_PARENT_PROCESS);
    }

    if args.first().map(String::as_str) == Some("--version") {
        println!("ChatFC27 {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    #[cfg(windows)]
    if args.first().map(String::as_str) == Some("--once") {
        let mut settings = win::storage::load_settings();
        let mut cache = win::sync::SyncCache::default();
        let outcome = win::sync::sync_once(&mut settings, &mut cache, true)?;
        println!("{}", outcome.club);
        return Ok(());
    }

    let usage = "Uso: ChatFC27.exe (modo bandeja) | snapshot SAVE [CLUBE_ID] | clubs SAVE | live-context SAVE | copy-overall SAVE COPIA CLUBE_ID JOGADOR_ID ATUAL NOVO SHA256 | copy-jersey SAVE COPIA CLUBE_ID JOGADOR_ID ATUAL NOVO SHA256 | verify-jersey ORIGINAL EDITADO NOVO_SAVE CLUBE_ID JOGADOR_ID ATUAL NOVO TITULO | fire-manager SAVE";
    let Some((command, source, rest)) = args
        .first()
        .zip(args.get(1))
        .map(|(command, source)| (command.as_str(), Path::new(source), &args[2..]))
    else {
        return Err(usage.into());
    };
    let raw = read_save(source)?;
    let save = SaveFile::parse(&raw)?;
    let output = match (command, rest) {
        ("tables", []) => {
            let list: Vec<_> = save
                .tables
                .iter()
                .map(|((db, name), def)| {
                    json!({
                        "db": db,
                        "name": name,
                        "records": def.written,
                        "fields": def.fields.keys().collect::<Vec<_>>()
                    })
                })
                .collect();
            json!(list)
        }
        ("dump-table", [table_name]) => {
            let table = save.table(table_name)?;
            let rows = save.active_rows(table_name)?;
            let mut records = Vec::new();
            for (_idx, row) in rows {
                let mut map = serde_json::Map::new();
                for (field_name, field_def) in &table.fields {
                    if field_def.field_type == 3 {
                        if let Ok(val) = SaveFile::value_int(row, field_def) {
                            map.insert(field_name.clone(), json!(val));
                        }
                    } else if field_def.field_type == 0 {
                        if let Ok(val) = SaveFile::value_str(row, field_def) {
                            map.insert(field_name.clone(), json!(val));
                        }
                    }
                }
                records.push(Value::Object(map));
            }
            json!(records)
        }
        ("live-context", []) => json!({"save_uid": fc27::live_context::read(&save)}),
        ("copy-overall", [destination, team, player, current, target, expected]) => {
            if sha256_hex(&raw) != *expected {
                return Err("O save não corresponde à revisão esperada.".into());
            }
            let patched = save.patch_overall(
                team.parse()?,
                player.parse()?,
                current.parse()?,
                target.parse()?,
            )?;
            let path = Path::new(destination);
            let mut copy = OpenOptions::new().write(true).create_new(true).open(path)?;
            if let Err(error) = copy.write_all(&patched).and_then(|()| copy.sync_all()) {
                drop(copy);
                let _ = fs::remove_file(path);
                return Err(error.into());
            }
            json!({"revision": sha256_hex(&patched)})
        }
        ("clubs", []) => save.overview(None)?["clubs"].clone(),
        ("snapshot", [] | [_]) => {
            let team = rest.first().map(|value| value.parse()).transpose()?;
            let path = fs::canonicalize(source)?;
            let career = env::var("CHATFC27_CAREER_ID").ok();
            let career_team = env::var("CHATFC27_CAREER_CLUB").ok();
            let identity = match (&career, &career_team) {
                (Some(career), Some(club)) => Some((career.as_str(), club.parse()?)),
                (None, None) => None,
                _ => return Err("A identidade da carreira está incompleta.".into()),
            };
            build_snapshot(&save, team, &path, identity)?
        }
        ("copy-jersey", [destination, team, player, current, new, expected]) => {
            if !sha256_hex(&raw).eq_ignore_ascii_case(expected) {
                return Err("O save não corresponde à revisão esperada.".into());
            }
            let (patched, report) = save.patch_jersey(
                team.parse()?,
                player.parse()?,
                current.parse()?,
                new.parse()?,
            )?;
            let target = Path::new(destination);
            let mut file = OpenOptions::new().write(true).create_new(true).open(target)?;
            if let Err(error) = file.write_all(&patched).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(target);
                return Err(error.into());
            }
            report
        }
        ("verify-jersey", [edited, resaved, team, player, current, new, title]) => {
            verify_save_copies(
                &raw,
                &read_save(Path::new(edited))?,
                &read_save(Path::new(resaved))?,
                team.parse()?,
                player.parse()?,
                current.parse()?,
                new.parse()?,
                title,
            )?
        }
        ("fire-manager", ..) => {
            let backup_path = format!("{}.pre-fire.bak", source.display());
            fs::copy(source, &backup_path)?;
            let (patched, mut report) = save.patch_fire_manager()?;
            fs::write(source, &patched)?;
            report["backup"] = json!(backup_path);
            report
        }
        _ => return Err(usage.into()),
    };
    println!("{}", serde_json::to_string(&output)?);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        #[cfg(windows)]
        {
            win::ui::run_tray_app().map_err(|e| -> Box<dyn Error> { e.into() })?;
            return Ok(());
        }
        #[cfg(not(windows))]
        {
            return Err("Modo bandeja disponível apenas no Windows. Passe um comando CLI.".into());
        }
    }
    run_cli(&args)
}
