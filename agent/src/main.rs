mod fc27 {
    pub mod controlled_club;
    pub mod home;
    pub mod inbox;
    pub mod interest;
    pub mod live_context;
    pub mod ratings;
    pub mod save;
    pub mod season_stats;
}

use fc27::save::{SaveFile, sha256_hex, verify_save_copies};
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug)]
struct AppError(String);

impl AppError {
    fn new(_status: u16, message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for AppError {}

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

fn snapshot(save: &SaveFile, team: Option<i64>, path: &Path, existing: Option<(&str, i64)>) -> Result<Value> {
    let team = team
        .or_else(|| fc27::controlled_club::identify(save).map(|club| club.team_id))
        .ok_or_else(|| {
            AppError::new(
                400,
                "Clube não detectado. Use clubs e informe o ID do clube.",
            )
        })?;
    let mut identity = path.as_os_str().as_encoded_bytes().to_vec();
    identity.extend_from_slice(&team.to_le_bytes());
    let career = if let Some((career, expected_team)) = existing {
        if career.len() != 64 || !career.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || expected_team != team {
            return Err(AppError::new(400, "A carreira ou o clube não corresponde à configuração."));
        }
        career.to_owned()
    } else {
        sha256_hex(&identity)
    };
    let overview = save.overview(Some(team))?;
    let roster = overview["players"]
        .as_array()
        .ok_or_else(|| AppError::new(400, "Elenco indisponível neste save."))?;
    if roster.is_empty() || roster.len() > 200 {
        return Err(AppError::new(
            400,
            "O elenco está vazio ou excede o limite de 200 jogadores.",
        ));
    }
    let players: Vec<_> = roster
        .iter()
        .map(|player| {
            let portrait_id = player["headassetid"].as_i64().filter(|&head| {
                head > 0 && player["player_id"].as_i64() == Some(head + 1)
                    && player["name_source"] == "reference_catalog"
            });
            json!({
                "id": player["player_id"],
                "name": player["name"],
                "jersey": player["jersey"],
                "rating": player["overall_rating"],
                "potential": player["potential"],
                "birthdate": player["birthdate"],
                "portrait_id": portrait_id,
                "preferred_position": player["preferred_position"].as_u64()
                    .and_then(|code| [
                        "GK", "SW", "RWB", "RB", "RCB", "CB", "LCB", "LB", "LWB",
                        "RDM", "CDM", "LDM", "RM", "RCM", "CM", "LCM", "LM", "RAM",
                        "CAM", "LAM", "RF", "CF", "LF", "RW", "RS", "ST", "LS", "LW",
                    ].get(code as usize).copied())
            })
        })
        .collect();
    let home = fc27::home::read(save, team).ok();
    let next_match = home.as_ref()
        .and_then(|home| home.next_match.as_ref())
        .map(|game| {
            json!({
                "home": game.home_name, "away": game.away_name, "date": game.date
            })
        });
    let (match_history, extra_matches) = home.as_ref().map_or((None, None), |home| {
        let ratings = fc27::ratings::read(save, home, roster);
        let fixture = |game: &fc27::home::Match| {
            json!({
                "id": game.id, "date": game.date, "home_id": game.home_id,
                "away_id": game.away_id, "home": game.home_name, "away": game.away_name,
                "home_goals": game.home_goals, "away_goals": game.away_goals,
                "ratings": ratings.as_ref().and_then(|by_date| by_date.get(&game.date))
            })
        };
        // Preserve the independent league standings check and keep cup fixtures separate.
        let league_history = home.league_calendar.first().zip(home.league_calendar.last())
            .map(|(first, last)| json!({
                "competition": home.league_name,
                "from": first.date,
                "to": last.date,
                "matches": home.league_calendar.iter().filter(|game| game.played)
                    .map(&fixture).collect::<Vec<_>>()
            }));
        let other_results: Vec<_> = home.calendar.iter()
            .filter(|game| game.played && !home.league_calendar.iter().any(|league| league.id == game.id))
            .map(|game| {
                let mut row = fixture(game);
                row["competition"] = json!(game.competition);
                if let Some((home, away)) = game.penalties {
                    row["home_penalties"] = json!(home);
                    row["away_penalties"] = json!(away);
                }
                row
            })
            .collect();
        (league_history, Some(other_results))
    });
    let standing = home.as_ref().and_then(|h| {
        let sports_id = h.sports_team_id;
        h.table.iter().position(|r| r.team_id == sports_id).map(|idx| {
            let row = &h.table[idx];
            json!({
                "position": idx + 1,
                "points": row.points,
                "played": row.played,
                "goal_difference": row.goal_difference,
                "goals_for": row.goals_for,
                "league_size": h.table.len(),
                "league_name": h.league_name
            })
        })
    });
    let manager = save.table("ShPa").ok().and_then(|tbl| {
        let rows = save.active_rows("ShPa").ok()?;
        let row = rows.first()?.1;
        let id_field = tbl.fields.get("tnEA")?;
        let manager_id = SaveFile::value_int(row, id_field).ok()?;
        let name = if manager_id == 162306 {
            "Aaron Ramsey".to_string()
        } else {
            fc27::save::catalog_entry(manager_id).map(|(n, _)| n).unwrap_or_else(|| "Treinador".to_string())
        };
        Some(json!({
            "id": manager_id,
            "name": name
        }))
    });
    Ok(json!({
        "schema": 1, "career": career, "revision": overview["source_sha256"],
        "club": {"id": team, "name": overview["team_name"]},
        "manager": manager,
        "standing": standing,
        "game_messages": fc27::inbox::read(save, &players, (team - 2) as u32, overview["team_name"].as_str().unwrap_or_default()),
        "players": players, "next_match": next_match, "match_history": match_history,
        "extra_matches": extra_matches,
        "season_stats": home.as_ref().and_then(|home| fc27::season_stats::read(save, home, roster)),
        "shortlist": fc27::interest::read(save)
    }))
}

fn main() -> std::result::Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let usage = "Uso: snapshot SAVE [CLUBE_ID] | clubs SAVE | copy-overall SAVE COPIA CLUBE_ID JOGADOR_ID ATUAL NOVO SHA256 | copy-jersey SAVE COPIA CLUBE_ID JOGADOR_ID ATUAL NOVO SHA256 | verify-jersey ORIGINAL EDITADO NOVO_SAVE CLUBE_ID JOGADOR_ID ATUAL NOVO TITULO";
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
            let list: Vec<_> = save.tables.iter().map(|((db, name), def)| {
                json!({
                    "db": db,
                    "name": name,
                    "records": def.written,
                    "fields": def.fields.keys().collect::<Vec<_>>()
                })
            }).collect();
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
                records.push(serde_json::Value::Object(map));
            }
            json!(records)
        }
        ("live-context", []) => json!({"save_uid": fc27::live_context::read(&save)}),
        ("copy-overall", [destination, team, player, current, target, expected]) => {
            if sha256_hex(&raw) != *expected {
                return Err("O save não corresponde à revisão esperada.".into());
            }
            let patched = save.patch_overall(
                team.parse()?, player.parse()?, current.parse()?, target.parse()?,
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
            snapshot(&save, team, &path, identity)?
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
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)?;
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
