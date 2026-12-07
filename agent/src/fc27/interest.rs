//! Read-only target-list profile observed across three saves of the same career.
use super::save::{SaveFile, catalog_entry};
use serde_json::{Value, json};
use std::collections::HashSet;

const HEADER: &[u8] = b"\xa0\x07\0\0\x01\x01\0\0\0\x01\xff\xff\x01";
const FOLLOWING: &[u8] = b"\xa1\xb9\x01\0\x01\x01\0\0\0\x01\xff\x03\x01\0\0\0\0";

fn parse(data: &[u8], start: usize) -> Option<Vec<(u32, Option<String>)>> {
    let tail = data.get(start..)?;
    let mut positions = tail.windows(HEADER.len()).enumerate()
        .filter_map(|(i, bytes)| (bytes == HEADER).then_some(start + i));
    let header = positions.next()?;
    if positions.next().is_some() { return None; }
    let count_at = header.checked_add(HEADER.len())?;
    let count = u32::from_le_bytes(data.get(count_at..count_at + 4)?.try_into().ok()?) as usize;
    if count > 500 { return None; }
    let rows_at = count_at + 4;
    let end = rows_at.checked_add(count.checked_mul(11)?)?;
    if data.get(end..end + FOLLOWING.len())? != FOLLOWING { return None; }
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(count);
    for row in data.get(rows_at..end)?.chunks_exact(11) {
        if row[0] != 1 || row[9] != 0 || row[10] != 0 { return None; }
        let id = u32::from_le_bytes(row[1..5].try_into().ok()?);
        if id == 0 || id > 500_000 || !seen.insert(id) { return None; }
        let name = catalog_entry(i64::from(id)).map(|entry| entry.0).filter(|s| !s.is_empty());
        result.push((id, name));
    }
    Some(result)
}

pub fn read(save: &SaveFile) -> Option<Vec<Value>> {
    let start = save.databases.iter().map(|db| db.offset + db.bytes).max()?;
    parse(&save.data, start).map(|players| players.into_iter()
        .map(|(id, name)| json!({"id": id, "name": name})).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(ids: &[u32]) -> Vec<u8> {
        let mut data = vec![0, 1, 2];
        data.extend_from_slice(HEADER);
        data.extend_from_slice(&(ids.len() as u32).to_le_bytes());
        for id in ids {
            data.push(1);
            data.extend_from_slice(&id.to_le_bytes());
            data.extend_from_slice(&42u32.to_le_bytes());
            data.extend_from_slice(&[0, 0]);
        }
        data.extend_from_slice(FOLLOWING);
        data
    }

    #[test]
    fn reads_targets_and_refuses_ambiguous_or_malformed_sections() {
        let data = fixture(&[252037, 266183]);
        let rows = parse(&data, 0).unwrap();
        assert_eq!(rows[0], (252037, Some("Fábio Silva".into())));
        assert_eq!(rows[1], (266183, Some("Justin Njinmah".into())));
        assert!(parse(&fixture(&[252037, 252037]), 0).is_none());
        let mut duplicate = data.clone();
        duplicate.extend_from_slice(&data);
        assert!(parse(&duplicate, 0).is_none());
        assert!(parse(&data[..data.len() - 1], 0).is_none());
        assert_eq!(parse(&fixture(&[]), 0).unwrap().len(), 0);
    }
}
