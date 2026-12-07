//! Read-only sports projection. Legacy overview/edit IDs remain unchanged.
//! Layout evidence: research/HOME-DATA-FINDINGS-20261023.md.
use super::save::SaveFile;
use crate::{AppError, Result};
use chrono::NaiveDate;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

fn unsupported() -> AppError {
    AppError::new(
        400,
        "Os dados de jogos deste arquivo ainda não puderam ser conferidos.",
    )
}
fn u16_at(d: &[u8], p: usize) -> u16 {
    u16::from_le_bytes([d[p], d[p + 1]])
}
fn u32_at(d: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(d[p..p + 4].try_into().unwrap())
}
fn text(d: &[u8]) -> String {
    String::from_utf8_lossy(d.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

fn shootout(status: u8, home: u8, away: u8) -> Option<(u8, u8)> {
    // Status 3 is decided on penalties; 0xff represents missing scores.
    (status == 3 && home != u8::MAX && away != u8::MAX && home != away).then_some((home, away))
}

fn cup_name(code: &str) -> Option<&'static str> {
    // The FC27 localization database identifies these cups as TrophyName_<id>.
    match code {
        "C201" => Some("Emirates FA Cup"),
        "C202" => Some("Carabao Cup"),
        "C203" => Some("EFL Trophy"),
        "C223" => Some("UEFA Champions League"),
        "C224" => Some("UEFA Europa League"),
        "C226" => Some("UEFA Conference League"),
        "C228" => Some("FA Community Shield"),
        _ => None,
    }
}

#[derive(Clone)]
struct Competition {
    level: u8,
    parent: u16,
    code: String,
}
#[derive(Clone)]
struct Standing {
    group: u16,
    team: i32,
    home: [u8; 5],
    away: [u8; 5],
    points: u8,
}
#[derive(Clone, Serialize)]
pub struct Match {
    pub id: u16,
    pub competition: String,
    pub date: String,
    pub time: String,
    pub home_id: i32,
    pub away_id: i32,
    pub home_name: String,
    pub away_name: String,
    pub home_goals: Option<u8>,
    pub away_goals: Option<u8>,
    pub penalties: Option<(u8, u8)>,
    pub played: bool,
    #[serde(skip)]
    pub competition_id: u16,
    #[serde(skip)]
    home_slot: u16,
    #[serde(skip)]
    away_slot: u16,
    #[serde(skip)]
    group: u16,
}
#[derive(Serialize)]
pub struct TableRow {
    pub team_id: i32,
    pub name: String,
    pub points: u16,
    pub played: u16,
    pub goal_difference: i16,
    pub goals_for: u16,
}
#[derive(Serialize)]
pub struct HomeData {
    pub sports_team_id: i32,
    pub league_name: String,
    pub next_match: Option<Match>,
    pub opponent_recent: Vec<Match>,
    pub table: Vec<TableRow>,
    pub calendar: Vec<Match>,
    pub league_calendar: Vec<Match>,
    #[serde(skip)]
    pub standing_start: usize,
}

fn valid_comp(d: &[u8], p: usize) -> bool {
    p + 49 <= d.len()
        && d[p..p + 2] == [255, 1]
        && u16_at(d, p + 2) == u16_at(d, p + 4)
        && (1..=9).contains(&d[p + 6])
        && d[p + 9..p + 49]
            .iter()
            .all(|b| *b == 0 || (32..=126).contains(b))
}

fn parse_structure(
    save: &SaveFile,
) -> Result<(
    BTreeMap<u16, Competition>,
    BTreeMap<u16, Standing>,
    usize,
    usize,
)> {
    let d = &save.data;
    let tail = save
        .databases
        .iter()
        .map(|db| db.offset + db.bytes)
        .max()
        .ok_or_else(unsupported)?;
    let seeds: Vec<_> = (tail..d.len().saturating_sub(98))
        .filter(|p| {
            d[*p..*p + 4] == [255, 1, 1, 0]
                && valid_comp(d, *p)
                && valid_comp(d, *p + 49)
                && u16_at(d, *p + 51) == 2
        })
        .collect();
    if seeds.len() != 1 {
        return Err(unsupported());
    }
    let mut p = seeds[0];
    let mut competitions = BTreeMap::new();
    while valid_comp(d, p) && usize::from(u16_at(d, p + 2)) == competitions.len() + 1 {
        if competitions.len() >= 10000 {
            return Err(unsupported());
        }
        competitions.insert(
            u16_at(d, p + 2),
            Competition {
                level: d[p + 6],
                parent: u16_at(d, p + 7),
                code: text(&d[p + 9..p + 16]),
            },
        );
        p += 49;
    }
    let comp_end = p;
    let seeds: Vec<_> = (comp_end..d.len().saturating_sub(69))
        .filter(|p| {
            d[*p..*p + 4] == [255, 1, 1, 0]
                && d[*p + 23..*p + 27] == [255, 1, 2, 0]
                && d[*p + 46..*p + 50] == [255, 1, 3, 0]
        })
        .collect();
    if seeds.len() != 1 {
        return Err(unsupported());
    }
    p = seeds[0];
    let standing_start = p;
    let mut standings = BTreeMap::new();
    while p + 23 <= d.len()
        && d[p..p + 2] == [255, 1]
        && usize::from(u16_at(d, p + 2)) == standings.len() + 1
        && u16_at(d, p + 4) != 0
    {
        let group = u16_at(d, p + 4);
        if standings.len() >= 20000 || competitions.get(&group).map(|c| c.level) != Some(5) {
            return Err(unsupported());
        }
        standings.insert(
            u16_at(d, p + 2),
            Standing {
                group,
                team: i32::from_le_bytes(d[p + 6..p + 10].try_into().unwrap()),
                home: d[p + 11..p + 16].try_into().unwrap(),
                away: d[p + 16..p + 21].try_into().unwrap(),
                points: d[p + 21],
            },
        );
        p += 23;
    }
    if standings.is_empty() {
        return Err(unsupported());
    }
    Ok((competitions, standings, comp_end, standing_start))
}

pub fn read(save: &SaveFile, legacy_team_id: i64) -> Result<HomeData> {
    let (comps, standings, start, end) = parse_structure(save)?;
    let teams = save.table("lyxL")?;
    let id = teams.fields.get("mCXg").ok_or_else(unsupported)?;
    let name = teams.fields.get("AUsv").ok_or_else(unsupported)?;
    if id.field_type != 3 || id.depth != 18 || name.field_type != 0 {
        return Err(unsupported());
    }
    let mut names = BTreeMap::new();
    for (_, row) in save.active_rows("lyxL")? {
        // The public legacy ID is packed + 1. Sports blocks use packed - 1.
        let sports_id = (SaveFile::value_int(row, id)? - 1) as i32;
        if names
            .insert(sports_id, SaveFile::value_str(row, name)?)
            .is_some()
        {
            return Err(unsupported());
        }
    }
    let sports_team_id = i32::try_from(legacy_team_id.checked_sub(2).ok_or_else(unsupported)?)
        .map_err(|_| unsupported())?;
    if !names.contains_key(&sports_team_id)
        || standings
            .values()
            .any(|s| s.team >= 0 && !names.contains_key(&s.team))
    {
        return Err(unsupported());
    }
    let league_links = save.table("qdZF")?;
    let team_field = league_links.fields.get("mCXg").ok_or_else(unsupported)?;
    let league_field = league_links.fields.get("aQrQ").ok_or_else(unsupported)?;
    let league_ids: Vec<_> = save
        .active_rows("qdZF")?
        .into_iter()
        .filter_map(|(_, row)| {
            (SaveFile::value_int(row, team_field).ok()? - 1 == i64::from(sports_team_id))
                .then(|| SaveFile::value_int(row, league_field).ok().map(|v| v - 1))
                .flatten()
        })
        .collect();
    if league_ids.len() != 1 {
        return Err(unsupported());
    }
    let league_code = format!("C{}", league_ids[0]);
    let leagues = save.table("onMQ")?;
    let league_id_field = leagues.fields.get("aQrQ").ok_or_else(unsupported)?;
    let league_name_field = leagues.fields.get("HEQX").ok_or_else(unsupported)?;
    let mut league_names = BTreeMap::new();
    for (_, row) in save.active_rows("onMQ")? {
        league_names.insert(
            format!("C{}", SaveFile::value_int(row, league_id_field)? - 1),
            SaveFile::value_str(row, league_name_field)?,
        );
    }
    let league_name = league_names
        .get(&league_code)
        .ok_or_else(unsupported)?
        .clone();
    let group_candidates: Vec<_> = standings
        .values()
        .filter(|s| s.team == sports_team_id)
        .filter_map(|s| {
            let group = comps.get(&s.group)?;
            let stage = comps.get(&group.parent)?;
            let competition = comps.get(&stage.parent)?;
            (stage.level == 4 && competition.level == 3 && competition.code == league_code)
                .then_some(s.group)
        })
        .collect();
    if group_candidates.len() != 1 {
        return Err(unsupported());
    }
    let league_group = group_candidates[0];
    let d = &save.data;
    let mut matches = Vec::new();
    let mut seen = HashSet::new();
    for p in start..end.saturating_sub(21) {
        if d[p + 1] != 1 || ![1, 255].contains(&d[p]) {
            continue;
        }
        let comp_id = u16_at(d, p + 4);
        let comp = match comps.get(&comp_id) {
            Some(c) if c.level == 3 => c,
            _ => continue,
        };
        let home_slot = u16_at(d, p + 13);
        let away_slot = u16_at(d, p + 17);
        let (h, a) = match (standings.get(&home_slot), standings.get(&away_slot)) {
            (Some(h), Some(a))
                if home_slot != away_slot && h.group == a.group && h.team >= 0 && a.team >= 0 =>
            {
                (h, a)
            }
            _ => continue,
        };
        if comps
            .get(&h.group)
            .and_then(|g| comps.get(&g.parent))
            .map(|stage| stage.parent)
            != Some(comp_id)
        {
            continue;
        }
        let raw_date = u32_at(d, p + 7);
        if !(19000101..=20991231).contains(&raw_date) {
            continue;
        }
        let date = match NaiveDate::from_ymd_opt(
            (raw_date / 10000) as i32,
            (raw_date / 100) % 100,
            raw_date % 100,
        ) {
            Some(date) => date,
            None => continue,
        };
        let time = u16_at(d, p + 11);
        let status = d[p + 21];
        let (hg, ag) = (d[p + 15], d[p + 19]);
        if time >= 2400
            || time % 100 >= 60
            || status > 3
            || (status == 0 && (hg != 255 || ag != 255))
            || (status > 0 && (hg == 255 || ag == 255))
        {
            continue;
        }
        let index = u16_at(d, p + 2);
        if !seen.insert(index) || matches.len() >= 20000 {
            return Err(unsupported());
        }
        matches.push(Match {
            id: index,
            competition: league_names
                .get(&comp.code)
                .cloned()
                .or_else(|| cup_name(&comp.code).map(str::to_owned))
                .unwrap_or_else(|| "Competição não informada".to_string()),
            date: date.to_string(),
            time: format!("{:02}:{:02}", time / 100, time % 100),
            home_id: h.team,
            away_id: a.team,
            home_name: names[&h.team].clone(),
            away_name: names[&a.team].clone(),
            home_goals: (status > 0).then_some(hg),
            away_goals: (status > 0).then_some(ag),
            penalties: shootout(status, d[p + 16], d[p + 20]),
            played: status > 0,
            competition_id: comp_id,
            home_slot,
            away_slot,
            group: h.group,
        });
    }
    // Fail closed if independent standings and match records disagree in this league.
    for (slot, standing) in standings
        .iter()
        .filter(|(_, s)| s.group == league_group && s.team >= 0)
    {
        let (mut home, mut away) = ([0u16; 5], [0u16; 5]);
        for game in matches
            .iter()
            .filter(|m| m.played && (*slot == m.home_slot || *slot == m.away_slot))
        {
            let (split, gf, ga) = if *slot == game.home_slot {
                (
                    &mut home,
                    game.home_goals.unwrap(),
                    game.away_goals.unwrap(),
                )
            } else {
                (
                    &mut away,
                    game.away_goals.unwrap(),
                    game.home_goals.unwrap(),
                )
            };
            split[if gf > ga {
                0
            } else if gf == ga {
                1
            } else {
                2
            }] += 1;
            split[3] += u16::from(gf);
            split[4] += u16::from(ga);
        }
        if home != standing.home.map(u16::from)
            || away != standing.away.map(u16::from)
            || 3 * (home[0] + away[0]) + home[1] + away[1] != u16::from(standing.points)
        {
            return Err(unsupported());
        }
    }
    let mut table: Vec<_> = standings
        .values()
        .filter(|s| s.group == league_group && s.team >= 0)
        .map(|s| {
            let goals_for = u16::from(s.home[3]) + u16::from(s.away[3]);
            TableRow {
                team_id: s.team,
                name: names[&s.team].clone(),
                points: u16::from(s.points),
                played: s.home[..3]
                    .iter()
                    .chain(&s.away[..3])
                    .map(|n| u16::from(*n))
                    .sum(),
                goals_for,
                goal_difference: goals_for as i16 - i16::from(s.home[4]) - i16::from(s.away[4]),
            }
        })
        .collect();
    table.sort_by_key(|r| {
        (
            std::cmp::Reverse(r.points),
            std::cmp::Reverse(r.goal_difference),
            std::cmp::Reverse(r.goals_for),
            r.team_id,
        )
    });
    if table.len() < 2 {
        return Err(unsupported());
    }
    matches.sort_by(|a, b| (&a.date, &a.time, a.id).cmp(&(&b.date, &b.time, b.id)));
    let calendar: Vec<_> = matches
        .iter()
        .filter(|m| sports_team_id == m.home_id || sports_team_id == m.away_id)
        .cloned()
        .collect();
    let league_calendar: Vec<_> = calendar
        .iter()
        .filter(|m| m.group == league_group)
        .cloned()
        .collect();
    // A double round-robin schedule is the currently corroborated league profile.
    if league_calendar.len() != 2 * (table.len() - 1) {
        return Err(unsupported());
    }
    let next_match = calendar.iter().find(|m| !m.played).cloned();
    let opponent_recent = next_match
        .as_ref()
        .map(|next| {
            let opponent = if next.home_id == sports_team_id {
                next.away_id
            } else {
                next.home_id
            };
            matches
                .iter()
                .rev()
                .filter(|m| {
                    m.played
                        && (m.home_id == opponent || m.away_id == opponent)
                        && (&m.date, &m.time) < (&next.date, &next.time)
                })
                .take(5)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Ok(HomeData {
        sports_team_id,
        league_name,
        next_match,
        opponent_recent,
        table,
        calendar,
        league_calendar,
        standing_start: end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_completed_shootouts_expose_penalties() {
        assert_eq!(shootout(3, 5, 4), Some((5, 4)));
        assert_eq!(shootout(2, 5, 4), None);
        assert_eq!(shootout(3, 255, 4), None);
        assert_eq!(shootout(3, 5, 5), None);
    }

    #[test]
    fn short_or_invalid_competition_records_are_rejected() {
        assert!(!valid_comp(&[], 0));
        assert!(!valid_comp(&[255; 98], 0));
        let mut record = [0; 49];
        record[..7].copy_from_slice(&[255, 1, 1, 0, 1, 0, 3]);
        assert!(valid_comp(&record, 0));
        record[4] = 2;
        assert!(!valid_comp(&record, 0));
    }

    #[test]
    fn selected_real_save_matches_sports_and_preserves_edit_ids() {
        let Ok(path) = std::env::var("FC27_HOME_SAVE") else {
            eprintln!("Real save check not run: set FC27_HOME_SAVE to a preserved sample.");
            return;
        };
        let raw = std::fs::read(&path).unwrap();
        let hash = super::super::save::sha256_hex(&raw);
        assert!(
            [
                "f899c8ab590f5cc4f4d14e2f52a7914857b985a69e6f8828c4fd0f1b16869c4c",
                "95269c937d0430dbcbe33c53d105bd2ad80079e359780a3bbcd2aa199f326fd3"
            ]
            .contains(&hash.as_str()),
            "Use a profiled preserved sample"
        );
        let mut save = SaveFile::parse(&raw).unwrap();
        let home = read(&save, 16).unwrap();
        assert_eq!(home.sports_team_id, 14);
        assert_eq!(home.league_name, "Premier League");
        assert_eq!(home.table.len(), 20);
        let row = &home.table[1];
        assert_eq!(
            (
                row.name.as_str(),
                row.points,
                row.played,
                row.goal_difference
            ),
            ("Nott'm Forest", 13, 6, 8)
        );
        let next = home.next_match.unwrap();
        assert_eq!(
            (next.home_name.as_str(), next.away_name.as_str()),
            ("Nott'm Forest", "Arsenal")
        );
        assert_eq!(
            (next.date.as_str(), next.time.as_str()),
            ("2026-10-17", "12:30")
        );
        assert_eq!(next.home_goals, None);
        assert_eq!(home.opponent_recent.len(), 5);
        assert!(home
            .opponent_recent
            .iter()
            .all(|m| m.played && (m.home_id == 1 || m.away_id == 1)));
        assert_eq!(
            home.calendar
                .iter()
                .filter(|m| m.competition == "Premier League")
                .count(),
            38
        );
        let overview = save.overview(Some(16)).unwrap();
        assert_eq!(overview["team_id"], 16);
        assert_eq!(overview["team_name"], "Nott'm Forest");
        assert_eq!(overview["players"].as_array().unwrap().len(), 24);
        assert!(read(&save, i64::MIN).is_err());
        // The independent standing total guard must refuse corrupted projection bytes.
        let (_, standings, _, _) = parse_structure(&save).unwrap();
        let slot = standings
            .iter()
            .find(|(_, s)| s.group == 820 && s.team == 14)
            .unwrap()
            .0;
        let (_, _, _, standing_start) = parse_structure(&save).unwrap();
        save.data[standing_start + (usize::from(*slot) - 1) * 23 + 21] ^= 1;
        assert!(read(&save, 16).is_err());
        assert_eq!(
            super::super::save::sha256_hex(&std::fs::read(path).unwrap()),
            hash
        );
    }
}
