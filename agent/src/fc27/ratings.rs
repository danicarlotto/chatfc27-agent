//! Candidate match ratings from the save; the game does not store a fixture ID here.
use super::{home::HomeData, save::SaveFile};
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn read(save: &SaveFile, home: &HomeData, roster: &[Value]) -> Option<BTreeMap<String, Vec<Value>>> {
    let table = save.table("TtHG").ok()?;
    let specs = [("ykFq", 19), ("HBfc", 19), ("Xxmh", 7), ("Amxm", 8)];
    if specs.iter().any(|(tag, depth)| table.fields.get(*tag)
        .map(|field| field.field_type != 3 || field.depth != *depth).unwrap_or(true)) {
        return None;
    }
    let mut players = HashMap::new();
    for player in roster {
        let (Some(id), Some(head)) = (player["player_id"].as_i64(), player["headassetid"].as_i64()) else { continue };
        if id.checked_sub(1) == Some(head) && head > 0 {
            if players.insert(head, (id, player["name"].clone())).is_some() { return None; }
        }
    }
    let eligible: HashSet<_> = home.calendar.iter().filter(|game| game.played)
        .filter(|game| home.calendar.iter().filter(|other| other.date == game.date && other.played).count() == 1)
        .map(|game| game.date.clone()).collect();
    let mut result: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut invalid_dates = HashSet::new();
    for (_, row) in save.active_rows("TtHG").ok()? {
        let value = |tag: &str| SaveFile::value_int(row, table.fields.get(tag)?).ok();
        let raw_date = value("HBfc")?.checked_add(20080101)?;
        let date = NaiveDate::parse_from_str(&format!("{raw_date:08}"), "%Y%m%d").ok()?.to_string();
        if !eligible.contains(&date) { continue; }
        let player_id = value("ykFq")?;
        let Some((id, name)) = players.get(&player_id) else { continue };
        let rating = value("Xxmh")? - 1;
        let minutes = value("Amxm")? - 1;
        if !seen.insert((date.clone(), *id)) || !(0..=10).contains(&rating) || !(0..=140).contains(&minutes) {
            invalid_dates.insert(date);
            continue;
        }
        result.entry(date).or_default().push(json!({
            "id": id, "name": name, "rating": rating, "minutes": minutes
        }));
    }
    for date in invalid_dates { result.remove(&date); }
    Some(result)
}
