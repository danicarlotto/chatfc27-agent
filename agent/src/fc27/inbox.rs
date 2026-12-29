//! Read the saved player conversation records without materializing game text.
use super::save::SaveFile;
use chrono::NaiveDate;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

const HEADER: &[u8] = b"\x04\0\0\0mvlp\x01\x01\x01\x14\0\0\0";
const NEXT_SECTION: &[u8] = b"\x04\0\0\0mrdp";
const PREFIX: &[u8] = b"CM_Chat_";
const MAX_SECTION: usize = 131_072;
const TRANSFER_REACTION: &str = "CM_Chat_TransferListed_BelowAvg_Unwanted_Message";
const TRANSFER_TRAILER: &[u8] = b"\x01\x01\0\0\0\x01\x0f\x27\0\0\x16\x01\xff\xff";

#[derive(Serialize)]
pub struct Message<'a> {
    player_id: u32,
    date: String,
    key: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    fixed_text: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    arguments: Option<Vec<String>>,
    #[serde(skip)]
    offset: usize,
}

struct Record<'a> {
    offset: usize,
    date: NaiveDate,
    direction: u8,
    key: &'a str,
    subject: u32,
    fixed_text: bool,
    arguments: Option<Vec<(u8, u32)>>,
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?))
}

fn arguments(data: &[u8]) -> Option<Vec<(u8, u32)>> {
    let count = u32_at(data, 1)? as usize;
    if data[0] != 1 || count > 8 { return None; }
    let end = 5 + 8 * count;
    if count > 0 && data.get(end) != Some(&255) { return None; }
    data.get(5..end)?.chunks_exact(8).map(|arg| {
        if arg[0] != 1 || arg[6..] != [1, 255] { return None; }
        Some((arg[5], u32_at(arg, 1)?))
    }).collect()
}

fn record(data: &[u8], offset: usize) -> Option<Record<'_>> {
    let header = data.get(offset.checked_sub(31)?..offset)?;
    if header[..2] != [1, 1] || header[6..15] != [0, 0, 0, 0, 1, 1, 0, 0, 0]
        || header[19] > 1 || !matches!(header[24], 0 | 255) || header[25..27] != [1, 1]
    {
        return None;
    }
    let length = u32_at(header, 27)? as usize;
    if !(PREFIX.len()+1..=128).contains(&length) { return None; }
    let key = data.get(offset..offset + length)?;
    if !key.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') || data.get(offset + length) != Some(&1) {
        return None;
    }
    let raw = u32_at(header, 20)?;
    let year = (raw / 10_000) as i32;
    if !(2000..=2120).contains(&year) { return None; }
    let key = std::str::from_utf8(key).ok()?;
    // The observed Portuguese transfer reaction has no rendered player/date variables.
    // Only reuse text for the same scenario and exact observed option/argument layout.
    let fixed_text = key == TRANSFER_REACTION && header[2..6] == [0x9d, 0xf0, 0xfb, 0xda]
        && header[24] == 0
        && data.get(offset + length..offset + length + TRANSFER_TRAILER.len()) == Some(TRANSFER_TRAILER);
    Some(Record {
        offset: offset - 31,
        date: NaiveDate::from_ymd_opt(year, raw / 100 % 100, raw % 100)?,
        direction: header[19],
        key,
        subject: u32_at(header, 15)?,
        fixed_text,
        arguments: arguments(&data[offset + length..]),
    })
}

fn group(data: &[u8], offset: usize) -> Option<(u32, usize)> {
    let header = data.get(offset.checked_sub(10)?..offset)?;
    if header[0] != 1 || header[5] != 1 { return None; }
    let id = u32_at(header, 1)?.checked_add(1)?;
    let count = u32_at(header, 6)? as usize;
    (id > 1 && id < 524_288 && (1..=100).contains(&count)).then_some((id, count))
}

fn parse<'a>(data: &'a [u8], roster: &HashSet<u32>, resolve: impl Fn(u8, u32) -> Option<String>) -> Option<Vec<Message<'a>>> {
    let mut headers = data.windows(HEADER.len()).enumerate().filter(|(_, bytes)| *bytes == HEADER);
    let start = headers.next()?.0 + HEADER.len();
    if headers.next().is_some() { return None; }
    let tail = data.get(start..data.len().min(start + MAX_SECTION))?;
    let end = tail.windows(NEXT_SECTION.len()).position(|bytes| bytes == NEXT_SECTION)?;
    let section = &tail[..end];

    let records: Vec<_> = section.windows(PREFIX.len()).enumerate()
        .filter_map(|(offset, bytes)| (bytes == PREFIX).then(|| record(section, offset)).flatten())
        .collect();
    let groups: Vec<_> = records.iter().enumerate()
        .filter_map(|(index, message)| group(section, message.offset).map(|(id, count)| (index, id, count)))
        .collect();
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for (position, &(start, player_id, count)) in groups.iter().enumerate() {
        let end = groups.get(position + 1).map_or(records.len(), |next| next.0);
        if end - start != count || !roster.contains(&player_id) { continue; }
        for message in &records[start..end] {
            if message.direction == 0 && seen.insert((player_id, message.date, message.key)) {
                result.push(Message {
                    player_id, date: message.date.to_string(), key: message.key,
                    fixed_text: message.fixed_text && message.subject == player_id - 1,
                    arguments: message.arguments.as_ref().and_then(|args| {
                        args.iter().map(|&(kind, value)| {
                            match (message.key, kind, value) {
                                ("CM_Chat_SquadReplacement_Message_2" | "CM_Chat_SquadReplacement_Message_2_MgrF", 13, 5) =>
                                    Some("@position:CB".to_owned()),
                                _ => resolve(kind, value),
                            }
                        }).collect()
                    }),
                    offset: message.offset,
                });
            }
        }
    }
    result.sort_by(|a, b| (&b.date, b.offset, b.player_id, b.key).cmp(&(&a.date, a.offset, a.player_id, a.key)));
    result.truncate(100);
    Some(result)
}

/// Clubs are stored by sports ID, two below the public `team_id` of the overview.
fn club_name(clubs: &Value, id: u32) -> Option<String> {
    clubs.as_array()?.iter()
        .find(|club| club["team_id"].as_u64() == Some(u64::from(id) + 2))
        .and_then(|club| club["name"].as_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

pub fn read<'a>(save: &'a SaveFile, roster: &[Value], clubs: &Value) -> Option<Vec<Message<'a>>> {
    let start = save.databases.iter().map(|table| table.offset + table.bytes).max()?;
    let ids = roster.iter().filter_map(|player| u32::try_from(player["id"].as_u64()?).ok()).collect();
    parse(save.data.get(start..)?, &ids, |kind, value| match (kind, value) {
        (22, 9999) => Some("Boss".to_owned()),
        // Type 15 is the manager's club or a past opponent; type 16 is the next opponent.
        (15 | 16, id) => club_name(clubs, id),
        // Both argument types store the referenced roster player's ID. Type 10
        // is used for the teammate named in a message contesting a lineup spot.
        // Emit @player:<id> when only a placeholder name is available locally so the server resolves it.
        (9 | 10, id) => roster.iter().find(|player| player["id"].as_u64() == Some(u64::from(id) + 1))
            .map(|player| {
                let name = player["name"].as_str().unwrap_or("");
                if !name.is_empty() && !name.starts_with("Jogador #") && !name.starts_with("Atleta da Base #") {
                    name.to_owned()
                } else {
                    format!("@player:{}", u64::from(id) + 1)
                }
            }),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn append_record_on(data: &mut Vec<u8>, date: u32, direction: u8, key: &[u8]) {
        let mut header = [0; 31];
        header[..2].copy_from_slice(&[1, 1]);
        header[10..12].copy_from_slice(&[1, 1]);
        header[19] = direction;
        header[20..24].copy_from_slice(&date.to_le_bytes());
        header[25..27].copy_from_slice(&[1, 1]);
        header[27..31].copy_from_slice(&(key.len() as u32).to_le_bytes());
        data.extend(header);
        data.extend(key);
        data.push(1);
    }

    fn append_record(data: &mut Vec<u8>, direction: u8, key: &[u8]) {
        append_record_on(data, 20260702, direction, key);
    }

    #[test]
    fn keeps_only_incoming_messages_for_the_matched_roster() {
        let mut data = HEADER.to_vec();
        data.extend([1, 90, 0, 0, 0, 1, 2, 0, 0, 0]);
        append_record(&mut data, 0, b"CM_Chat_Welcome_Message");
        append_record(&mut data, 1, b"CM_Chat_Welcome_Answer_Long_2");
        data.extend(NEXT_SECTION);
        let messages = parse(&data, &HashSet::from([91]), |_, _| None).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].player_id, 91);
        assert_eq!(messages[0].date, "2026-07-02");
        assert_eq!(messages[0].key, "CM_Chat_Welcome_Message");
        assert!(parse(&data, &HashSet::from([92]), |_, _| None).unwrap().is_empty());
        data[HEADER.len() + 6] = 3;
        assert!(parse(&data, &HashSet::from([91]), |_, _| None).unwrap().is_empty());
    }

    #[test]
    fn reuses_transfer_text_only_for_the_observed_layout_and_player() {
        let mut data = HEADER.to_vec();
        data.extend([1, 90, 0, 0, 0, 1, 1, 0, 0, 0]);
        let header = data.len();
        append_record(&mut data, 0, TRANSFER_REACTION.as_bytes());
        data[header + 2..header + 6].copy_from_slice(&[0x9d, 0xf0, 0xfb, 0xda]);
        data[header + 15] = 90;
        data.pop();
        let tail = data.len();
        data.extend(TRANSFER_TRAILER);
        data.extend(NEXT_SECTION);
        let ids = HashSet::from([91]);
        assert!(parse(&data, &ids, |_, _| None).unwrap()[0].fixed_text);
        data[header + 15] = 89;
        assert!(!parse(&data, &ids, |_, _| None).unwrap()[0].fixed_text);
        data[header + 15] = 90;
        data[tail + 2] = 1;
        assert!(!parse(&data, &ids, |_, _| None).unwrap()[0].fixed_text);
    }

    #[test]
    fn resolves_replacement_arguments_in_game_order() {
        let mut data = HEADER.to_vec();
        data.extend([1, 90, 0, 0, 0, 1, 1, 0, 0, 0]);
        append_record(&mut data, 0, b"CM_Chat_PlayerReqReplacement_RequestToReplaceInjured");
        data.extend(2u32.to_le_bytes());
        data.push(1);
        data.extend(232730u32.to_le_bytes());
        data.extend([9, 1, 255]);
        data.extend([1, 15, 39, 0, 0, 22, 1, 255, 255]);
        data.extend(NEXT_SECTION);

        let ids = HashSet::from([91]);
        let messages = parse(&data, &ids, |kind, id| match (kind, id) {
            (9, 232730) => Some("Daichi Kamada".into()),
            (22, 9999) => Some("Boss".into()),
            _ => None,
        }).unwrap();
        assert_eq!(messages[0].arguments, Some(vec!["Daichi Kamada".into(), "Boss".into()]));
        assert!(parse(&data, &ids, |_, _| None).unwrap()[0].arguments.is_none());
    }

    #[test]
    fn names_any_club_by_sports_id() {
        let clubs = serde_json::json!([{"team_id": 97, "name": "Leicester City"}, {"team_id": 93, "name": "Derby County"}]);
        assert_eq!(club_name(&clubs, 91).as_deref(), Some("Derby County"));
        assert_eq!(club_name(&clubs, 93), None);
    }

    #[test]
    fn orders_newest_first_and_breaks_same_day_ties_by_save_order() {
        let mut data = HEADER.to_vec();
        data.extend([1, 90, 0, 0, 0, 1, 4, 0, 0, 0]);
        append_record_on(&mut data, 20261026, 0, b"CM_Chat_PFR_Message");
        append_record_on(&mut data, 20261026, 1, b"CM_Chat_PFR_Answer_Long_1");
        append_record_on(&mut data, 20261126, 0, b"CM_Chat_Z_First");
        append_record_on(&mut data, 20261126, 0, b"CM_Chat_A_Second");
        data.extend(NEXT_SECTION);

        let messages = parse(&data, &HashSet::from([91]), |_, _| None).unwrap();
        let ordered: Vec<_> = messages.iter().map(|m| (m.date.as_str(), m.key)).collect();
        assert_eq!(ordered, vec![
            ("2026-11-26", "CM_Chat_A_Second"),
            ("2026-11-26", "CM_Chat_Z_First"),
            ("2026-10-26", "CM_Chat_PFR_Message"),
        ]);
    }
}
