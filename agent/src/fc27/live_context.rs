//! Read the Live Editor marker already persisted in a career save.
//! This never creates a marker or invokes the potentially mutating GetSaveUID API.

use super::save::{SaveFile, TableDef};

// The schema's agentid minimum is 1; the packed save stores real ID minus 1.
const MARKER_AGENT_RAW_ID: i64 = 499_998;

fn supported_fields(table: &TableDef) -> bool {
    [
        ("GsxF", 3, 19),
        ("HdeP", 0, 640),
        ("rREd", 0, 640),
        ("xnfZ", 0, 640),
    ]
    .iter()
    .all(|(tag, kind, depth)| {
        table
            .fields
            .get(*tag)
            .is_some_and(|field| field.field_type == *kind && field.depth == *depth)
    })
}

/// Return a unique, existing Live/Editor agent marker's 31-character UID.
/// Missing or ambiguous tables/records, unexpected schemas and malformed IDs
/// remain unavailable rather than being matched by team or roster similarity.
pub fn read(save: &SaveFile) -> Option<String> {
    let table = save.table("eqXx").ok()?;
    if !supported_fields(table) {
        return None;
    }
    let agent_id = table.fields.get("GsxF")?;
    let mut marker = None;
    for (_, row) in save.active_rows("eqXx").ok()? {
        if SaveFile::value_int(row, agent_id).ok()? != MARKER_AGENT_RAW_ID {
            continue;
        }
        if marker.is_some()
            || SaveFile::value_str(row, table.fields.get("HdeP")?).ok()? != "Live"
            || SaveFile::value_str(row, table.fields.get("rREd")?).ok()? != "Editor"
        {
            return None;
        }
        let uid = SaveFile::value_str(row, table.fields.get("xnfZ")?).ok()?;
        if uid.len() != 31
            || !uid
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return None;
        }
        marker = Some(uid);
    }
    marker
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fc27::save::FieldDef;
    use std::collections::BTreeMap;

    const UID: &str = "4ae02cc0d6414b4e9e31cfff17a7532";
    const OTHER_UID: &str = "bd66001908f14f80a78c18e99683d10";

    fn fixture(rows: &[(u32, &str, &str, &str, bool)]) -> SaveFile {
        let stride = 244;
        let mut data = Vec::new();
        for (id, first, last, uid, deleted) in rows {
            let mut row = vec![0; stride];
            for (offset, text) in [(0, *first), (80, *uid), (160, *last)] {
                let bytes = text.as_bytes();
                assert!(bytes.len() < 80);
                row[offset..offset + bytes.len()].copy_from_slice(bytes);
            }
            assert!(*id < (1 << 19));
            row[240..244].copy_from_slice(&id.to_le_bytes());
            if *deleted {
                row[stride - 1] |= 0x80;
            }
            data.extend_from_slice(&row);
        }
        let fields = BTreeMap::from([
            (
                "GsxF".to_owned(),
                FieldDef {
                    field_type: 3,
                    bit_offset: 1920,
                    depth: 19,
                },
            ),
            (
                "HdeP".to_owned(),
                FieldDef {
                    field_type: 0,
                    bit_offset: 0,
                    depth: 640,
                },
            ),
            (
                "rREd".to_owned(),
                FieldDef {
                    field_type: 0,
                    bit_offset: 1280,
                    depth: 640,
                },
            ),
            (
                "xnfZ".to_owned(),
                FieldDef {
                    field_type: 0,
                    bit_offset: 640,
                    depth: 640,
                },
            ),
        ]);
        let table = TableDef {
            header: 0,
            end: data.len(),
            stride,
            capacity: rows.len(),
            written: rows.len(),
            cancelled: rows.iter().filter(|row| row.4).count(),
            records: 0,
            fields,
        };
        SaveFile {
            raw: Vec::new(),
            data,
            frame_offset: 0,
            compressed_size: 0,
            decoded_size: 0,
            databases: Vec::new(),
            tables: BTreeMap::from([((1, "eqXx".to_owned()), table)]),
        }
    }

    #[test]
    fn reads_existing_marker_and_ignores_other_agents_and_deleted_records() {
        let save = fixture(&[
            (12, "Live", "Editor", OTHER_UID, false),
            (499_998, "Live", "Editor", OTHER_UID, true),
            (499_998, "Live", "Editor", UID, false),
        ]);
        let before = save.data.clone();
        assert_eq!(read(&save).as_deref(), Some(UID));
        assert_eq!(save.data, before);
    }

    #[test]
    fn refuses_missing_duplicate_or_misnamed_marker() {
        assert_eq!(read(&fixture(&[])), None);
        assert_eq!(read(&fixture(&[(12, "Live", "Editor", UID, false)])), None);
        for (first, last) in [("Other", "Editor"), ("Live", "Other"), ("live", "Editor")] {
            assert_eq!(read(&fixture(&[(499_998, first, last, UID, false)])), None);
        }
        assert_eq!(
            read(&fixture(&[
                (499_998, "Live", "Editor", UID, false),
                (499_998, "Live", "Editor", UID, false),
            ])),
            None
        );
    }

    #[test]
    fn refuses_malformed_uid_schema_and_ambiguous_table() {
        for uid in [
            "",
            "4ae02cc0d6414b4e9e31cfff17a753",
            "4ae02cc0d6414b4e9e31cfff17a75320",
            "4AE02CC0D6414B4E9E31CFFF17A7532",
            "4ae02cc0d6414b4e9e31cfff17a753z",
        ] {
            assert_eq!(
                read(&fixture(&[(499_998, "Live", "Editor", uid, false)])),
                None
            );
        }
        let mut save = fixture(&[(499_998, "Live", "Editor", UID, false)]);
        let table = save.tables.get(&(1, "eqXx".to_owned())).unwrap().clone();
        for tag in ["GsxF", "HdeP", "rREd", "xnfZ"] {
            let mut altered = table.clone();
            altered.fields.get_mut(tag).unwrap().depth += 1;
            save.tables.insert((1, "eqXx".to_owned()), altered);
            assert_eq!(read(&save), None);
        }
        save.tables.insert((1, "eqXx".to_owned()), table.clone());
        save.tables.insert((0, "eqXx".to_owned()), table);
        assert_eq!(read(&save), None);
    }
}
