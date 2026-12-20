//! Read-only FitnessManager ("fitm") profile observed in three FC27 careers.
//! Each 20-byte row: 0x01, player ID - 1 (u32), 0xffffffff, fitness, injury severity,
//! two injury descriptors, expected return date (u32 yyyymmdd), three trailing bytes.
//! Healthy rows carry severity 0 and the placeholder date 2008-01-01.
use super::save::SaveFile;
use chrono::NaiveDate;
use std::collections::HashMap;

const HEADER: &[u8] = b"mtif\x01\x01\x01\0\0\0\0\x01";
const ROW: usize = 20;

fn parse(data: &[u8], start: usize) -> Option<HashMap<u32, String>> {
    let tail = data.get(start..)?;
    let mut positions = tail.windows(HEADER.len()).enumerate()
        .filter_map(|(i, bytes)| (bytes == HEADER).then_some(start + i));
    let header = positions.next()?;
    if positions.next().is_some() { return None; }
    let count_at = header + HEADER.len();
    let count = u32::from_le_bytes(data.get(count_at..count_at + 4)?.try_into().ok()?) as usize;
    if count == 0 || count > 50_000 { return None; }
    let rows = data.get(count_at + 4..count_at + 4 + count.checked_mul(ROW)?)?;
    let mut injured = HashMap::new();
    for row in rows.chunks_exact(ROW) {
        if row[0] != 1 || row[5..9] != [0xff; 4] { return None; }
        if row[10] == 0 { continue; }
        let id = u32::from_le_bytes(row[1..5].try_into().ok()?).checked_add(1)?;
        let date = u32::from_le_bytes(row[13..17].try_into().ok()?);
        if date < 2009_01_01 { continue; }
        let Some(day) = NaiveDate::from_ymd_opt((date / 10_000) as i32, (date / 100) % 100, date % 100) else { continue };
        injured.insert(id, day.format("%Y-%m-%d").to_string());
    }
    Some(injured)
}

/// Expected return date of each injured player, keyed by the roster player ID.
/// `None` when the section is missing or does not match the observed profile.
pub fn read(save: &SaveFile) -> Option<HashMap<u32, String>> {
    let start = save.databases.iter().map(|db| db.offset + db.bytes).max()?;
    parse(&save.data, start)
}
