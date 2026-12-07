//! Read-only club statistics grouped by the competition IDs in the saved calendar.
use super::{home::HomeData, save::SaveFile};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

const RECORD_BYTES: usize = 64;
// The FC27 profile reserves 5,999 standings slots before the statistics header.
const STATS_HEADER_OFFSET: usize = 5_999 * 23;
const MAX_RECORDS: usize = 32_000;

#[derive(Debug, PartialEq, Serialize)]
struct PlayerStats {
    id: u32,
    appearances: u32,
    minutes: u32,
    goals: u32,
    assists: u32,
    rating_total: u32,
    clean_sheets: u32,
}

#[derive(Serialize)]
struct CompetitionStats<'a> {
    name: &'a str,
    matches: usize,
    players: Vec<PlayerStats>,
}

#[derive(Serialize)]
pub struct SeasonStats<'a> {
    through_date: &'a str,
    competitions: Vec<CompetitionStats<'a>>,
}

fn bits(record: &[u8], start: usize, width: usize) -> u32 {
    let first = start / 8;
    let end = (start + width).div_ceil(8);
    let mut word = [0; 4];
    word[..end - first].copy_from_slice(&record[first..end]);
    (u32::from_le_bytes(word) >> (start % 8)) & ((1 << width) - 1)
}

fn records(data: &[u8], standing_start: usize) -> Option<impl Iterator<Item = &[u8]>> {
    let start = standing_start.checked_add(STATS_HEADER_OFFSET)?;
    let header = data.get(start..start + 7)?;
    if header[..4] != [0, 1, 1, 1] || header[6] != 0 {
        return None;
    }
    let slots = usize::from(u16::from_le_bytes([header[4], header[5]]));
    if slots == 0 || slots > MAX_RECORDS {
        return None;
    }
    let end = start + 7 + slots * RECORD_BYTES;
    if data.get(end..end + 3)? != [0, 1, 1] {
        return None;
    }
    let rows = data.get(start + 7..end)?.chunks_exact(RECORD_BYTES);
    if rows.clone().any(|row| row[1] != 1) {
        return None;
    }
    Some(rows)
}

fn player_stats(row: &[u8], id: u32) -> PlayerStats {
    // Ratings are accumulated in tenths. Player keys use the same packed ID as the squad.
    PlayerStats {
        id,
        minutes: bits(row, 65, 15),
        rating_total: bits(row, 80, 12),
        goals: bits(row, 104, 7),
        appearances: bits(row, 125, 7),
        assists: bits(row, 139, 7),
        clean_sheets: bits(row, 170, 6),
    }
}

pub fn read<'a>(save: &SaveFile, home: &'a HomeData, roster: &[Value]) -> Option<SeasonStats<'a>> {
    let latest = home.calendar.iter().rfind(|game| game.played)?;
    let mut fixtures = BTreeMap::<_, Vec<_>>::new();
    for game in home.calendar.iter().filter(|game| game.played) {
        // Preseason tournaments and competitions without a resolved name are outside this scope.
        if game.competition != "Competição não informada" {
            fixtures.entry(game.competition_id).or_default().push(game);
        }
    }
    let roster: HashSet<_> = roster
        .iter()
        .filter_map(|player| u32::try_from(player["player_id"].as_u64()?).ok())
        .collect();
    let mut by_competition = BTreeMap::<_, Vec<_>>::new();
    for row in records(&save.data, home.standing_start)? {
        if i64::from(bits(row, 16, 18)) != i64::from(home.sports_team_id) + 1 {
            continue;
        }
        let id = bits(row, 34, 19);
        let competition = bits(row, 53, 11) as u16;
        if roster.contains(&id) && fixtures.contains_key(&competition) {
            by_competition.entry(competition).or_default().push(row);
        }
    }
    let mut competitions = Vec::new();
    for (competition, rows) in by_competition {
        let games = &fixtures[&competition];
        let dates: HashSet<u32> = games
            .iter()
            .filter_map(|game| game.date.replace('-', "").parse().ok())
            .collect();
        let mut identifiers = HashSet::new();
        let mut linked_appearance = false;
        let mut players = Vec::new();
        for row in rows {
            let stats = player_stats(row, bits(row, 34, 19));
            if !identifiers.insert(stats.id)
                || stats.appearances as usize > games.len()
                || stats.minutes < stats.appearances
                || stats.minutes > stats.appearances * 140
                || stats.rating_total > stats.appearances * 100
                || stats.clean_sheets > stats.appearances
                || (stats.appearances == 0 && (stats.goals != 0 || stats.assists != 0))
            {
                players.clear();
                break;
            }
            // Confirm the club/competition link against the dates in the five embedded match records.
            for start in [176, 244, 312, 380, 448] {
                let date = bits(row, start + 3, 20);
                if date > 0 && dates.contains(&(20_000_000 + date)) && bits(row, start + 23, 7) > 0
                {
                    linked_appearance = true;
                }
            }
            players.push(stats);
        }
        if linked_appearance && !players.is_empty() {
            players.sort_by_key(|player| player.id);
            competitions.push(CompetitionStats {
                name: &games[0].competition,
                matches: games.len(),
                players,
            });
        }
    }
    (!competitions.is_empty()).then_some(SeasonStats {
        through_date: &latest.date,
        competitions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stats_from_the_fc27_record_profile() {
        // Saved Premier League row for Anan Khalaili.
        let row = [
            0x00, 0x01, 0x08, 0x07, 0xa4, 0x53, 0x44, 0x66, 0x9a, 0x02, 0x15, 0x01, 0x00, 0x02,
            0x00, 0x80, 0x40, 0x10, 0x00, 0x00, 0x10, 0x08,
        ];
        let id = bits(&row, 34, 19);
        assert_eq!(
            player_stats(&row, id),
            PlayerStats {
                id: 70_889,
                appearances: 4,
                minutes: 333,
                goals: 2,
                assists: 2,
                rating_total: 277,
                clean_sheets: 2,
            }
        );
    }

    #[test]
    fn refuses_missing_or_truncated_statistics_block() {
        let mut data = vec![0; STATS_HEADER_OFFSET];
        data.extend([0, 1, 1, 1, 1, 0, 0]);
        let mut row = [0; RECORD_BYTES];
        row[1] = 1;
        data.extend(row);
        assert!(records(&data, 0).is_none());
        data.extend([0, 1, 1]);
        assert_eq!(records(&data, 0).unwrap().count(), 1);
        data[STATS_HEADER_OFFSET + 8] = 0;
        assert!(records(&data, 0).is_none());
    }
}
