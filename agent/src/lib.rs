pub mod fc27 {
    pub mod controlled_club;
    pub mod fitness;
    pub mod home;
    pub mod inbox;
    pub mod interest;
    pub mod live_context;
    pub mod ratings;
    pub mod save;
    pub mod season_stats;
}

#[cfg(feature = "wasm")]
pub mod wasm;

use fc27::save::{SaveFile, sha256_hex};
use serde_json::{Value, json};
use std::{error::Error, fmt, path::Path};

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug)]
pub struct AppError(pub String);

impl AppError {
    pub fn new(_status: u16, message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Error for AppError {}

fn position_name(code: u64) -> Option<&'static str> {
    [
        "GK", "SW", "RWB", "RB", "RCB", "CB", "LCB", "LB", "LWB",
        "RDM", "CDM", "LDM", "RM", "RCM", "CM", "LCM", "LM", "RAM",
        "CAM", "LAM", "RF", "CF", "LF", "RW", "RS", "ST", "LS", "LW",
    ]
    .get(code as usize)
    .copied()
}

pub fn build_snapshot(
    save: &SaveFile,
    team: Option<i64>,
    path_hint: &Path,
    existing: Option<(&str, i64)>,
) -> Result<Value> {
    let team = team
        .or_else(|| fc27::controlled_club::identify(save).map(|club| club.team_id))
        .ok_or_else(|| {
            AppError::new(
                400,
                "Clube não detectado. Use clubs e informe o ID do clube.",
            )
        })?;
    let mut identity = path_hint.as_os_str().as_encoded_bytes().to_vec();
    identity.extend_from_slice(&team.to_le_bytes());
    let career = if let Some((career, expected_team)) = existing {
        if career.len() != 64
            || !career
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || expected_team != team
        {
            return Err(AppError::new(
                400,
                "A carreira ou o clube não corresponde à configuração.",
            ));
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
    let fitness = fc27::fitness::read(save);
    let players: Vec<_> = roster
        .iter()
        .map(|player| {
            let head = player["headassetid"].as_i64().filter(|&h| h >= 0 && h <= 500_000);
            let portrait_id = head.filter(|&h| {
                h > 0
                    && player["player_id"].as_i64() == Some(h + 1)
                    && player["name_source"] == "reference_catalog"
            });
            let mut row = json!({
                "id": player["player_id"],
                "name": player["name"],
                "headassetid": head,
                "name_codes": player["name_codes"],
                "jersey": player["jersey"],
                "rating": player["overall_rating"],
                "potential": player["potential"],
                "birthdate": player["birthdate"],
                "contract_until": player["contract_until"],
                "portrait_id": portrait_id,
                "preferred_position": player["preferred_position"].as_u64().and_then(position_name),
                "alternate_positions": player["alternate_positions"].as_array().map(|codes| codes
                    .iter()
                    .filter_map(|code| code.as_u64().and_then(position_name))
                    .collect::<Vec<_>>())
            });
            // Absent when the fitness section is unreadable; a null date means not injured.
            if let Some(report) = &fitness {
                let id = player["player_id"].as_u64().and_then(|id| u32::try_from(id).ok());
                row["injured_until"] = json!(id.and_then(|id| report.injured.get(&id)));
                row["fitness"] = json!(id.map(|id| report.level(id)));
            }
            row
        })
        .collect();
    let home = fc27::home::read(save, team).ok();
    let next_match = home
        .as_ref()
        .and_then(|home| home.next_match.as_ref().map(|game| (home, game)))
        .map(|(home, game)| {
            let opponent = if game.home_id == home.sports_team_id {
                game.away_id
            } else {
                game.home_id
            };
            let opponent_standing = home
                .table
                .iter()
                .position(|row| row.team_id == opponent)
                .map(|idx| {
                    let row = &home.table[idx];
                    json!({
                        "position": idx + 1, "points": row.points, "played": row.played,
                        "goal_difference": row.goal_difference
                    })
                });
            let opponent_form: Vec<_> = home
                .opponent_recent
                .iter()
                .map(|m| {
                    json!({
                        "date": m.date, "home": m.home_name, "away": m.away_name,
                        "home_goals": m.home_goals, "away_goals": m.away_goals
                    })
                })
                .collect();
            json!({
                "home": game.home_name, "away": game.away_name, "date": game.date,
                "opponent_standing": opponent_standing, "opponent_form": opponent_form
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
        let league_history = home
            .league_calendar
            .first()
            .zip(home.league_calendar.last())
            .map(|(first, last)| {
                json!({
                    "competition": home.league_name,
                    "from": first.date,
                    "to": last.date,
                    "matches": home.league_calendar.iter().filter(|game| game.played)
                        .map(&fixture).collect::<Vec<_>>()
                })
            });
        let other_results: Vec<_> = home
            .calendar
            .iter()
            .filter(|game| {
                game.played && !home.league_calendar.iter().any(|league| league.id == game.id)
            })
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
            "Treinador".to_string()
        };
        Some(json!({
            "id": manager_id,
            "name": name
        }))
    });
    let save_uid = fc27::live_context::read(save);
    let mut payload = json!({
        "schema": 1,
        "career": career,
        "revision": overview["source_sha256"],
        "club": {"id": team, "name": overview["team_name"]},
        "manager": manager,
        "standing": standing,
        "game_messages": fc27::inbox::read(save, &players, &overview["clubs"]),
        "players": players,
        "next_match": next_match,
        "match_history": match_history,
        "extra_matches": extra_matches,
        "season_stats": home.as_ref().and_then(|home| fc27::season_stats::read(save, home, roster)),
        "shortlist": fc27::interest::read(save)
    });
    if let Some(uid) = save_uid {
        payload["save_uid"] = json!(uid);
    }
    Ok(payload)
}
