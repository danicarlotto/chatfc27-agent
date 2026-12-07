//! Conservative club identification from the career-specific team sheets and tactics.
//! Returns no match when the evidence is missing, ambiguous, or structurally different.

use super::save::{FieldDef, SaveFile, TableDef};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlledClub {
    /// Existing Underpitch team ID: the stored `lyxL.mCXg` value plus one.
    pub team_id: i64,
    pub name: String,
}

fn field<'a>(
    table: &'a TableDef,
    name: &str,
    field_type: u32,
    depth: usize,
) -> Option<&'a FieldDef> {
    table
        .fields
        .get(name)
        .filter(|field| field.field_type == field_type && field.depth == depth)
}

fn unique_team_id(save: &SaveFile, table_name: &str) -> Option<i64> {
    let table = save.table(table_name).ok()?;
    let team_field = field(table, "mCXg", 3, 18)?;
    let mut rows = save.active_rows(table_name).ok()?.into_iter();
    let first = SaveFile::value_int(rows.next()?.1, team_field).ok()?;
    for (_, row) in rows {
        if SaveFile::value_int(row, team_field).ok()? != first {
            return None;
        }
    }
    Some(first)
}

/// Resolve a unique club only when both career-specific tables agree on one team,
/// and exactly one active teams record supplies a nonempty name. This identifies
/// the supported save profile; it is not a guarantee for every FC27 save layout.
pub fn identify(save: &SaveFile) -> Option<ControlledClub> {
    let sheet_team = unique_team_id(save, "zdMM")?;
    if unique_team_id(save, "emmj")? != sheet_team {
        return None;
    }

    let teams = save.table("lyxL").ok()?;
    let team_field = field(teams, "mCXg", 3, 18)?;
    let name_field = field(teams, "AUsv", 0, 480)?;
    let mut match_name = None;
    for (_, row) in save.active_rows("lyxL").ok()? {
        if SaveFile::value_int(row, team_field).ok()? == sheet_team {
            if match_name.is_some() {
                return None;
            }
            let name = SaveFile::value_str(row, name_field).ok()?;
            if name.trim().is_empty() || name.chars().any(char::is_control) {
                return None;
            }
            match_name = Some(name);
        }
    }
    Some(ControlledClub {
        team_id: sheet_team.checked_add(1)?,
        name: match_name?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn fixture(sheets: &[u32], tactics: &[u32], teams: &[(u32, &str)]) -> SaveFile {
        let mut data = Vec::new();
        let mut tables = BTreeMap::new();
        for (tag, ids) in [("zdMM", sheets), ("emmj", tactics)] {
            let records = data.len();
            for id in ids {
                data.extend_from_slice(&id.to_le_bytes());
            }
            tables.insert(
                (0, tag.to_owned()),
                TableDef {
                    header: 0,
                    end: data.len(),
                    stride: 4,
                    capacity: ids.len(),
                    written: ids.len(),
                    cancelled: 0,
                    records,
                    fields: BTreeMap::from([(
                        "mCXg".to_owned(),
                        FieldDef {
                            field_type: 3,
                            bit_offset: 0,
                            depth: 18,
                        },
                    )]),
                },
            );
        }
        let records = data.len();
        for (id, name) in teams {
            let mut row = [0u8; 64];
            row[..3].copy_from_slice(&id.to_le_bytes()[..3]);
            let bytes = name.as_bytes();
            assert!(bytes.len() < 60);
            row[3..3 + bytes.len()].copy_from_slice(bytes);
            data.extend_from_slice(&row);
        }
        tables.insert(
            (1, "lyxL".to_owned()),
            TableDef {
                header: 0,
                end: data.len(),
                stride: 64,
                capacity: teams.len(),
                written: teams.len(),
                cancelled: 0,
                records,
                fields: BTreeMap::from([
                    (
                        "mCXg".to_owned(),
                        FieldDef {
                            field_type: 3,
                            bit_offset: 0,
                            depth: 18,
                        },
                    ),
                    (
                        "AUsv".to_owned(),
                        FieldDef {
                            field_type: 0,
                            bit_offset: 24,
                            depth: 480,
                        },
                    ),
                ]),
            },
        );
        SaveFile {
            raw: Vec::new(),
            data,
            frame_offset: 0,
            compressed_size: 0,
            decoded_size: 0,
            databases: Vec::new(),
            tables,
        }
    }

    #[test]
    fn identifies_consensus_and_preserves_legacy_team_id() {
        let save = fixture(
            &[15, 15],
            &[15, 15, 15],
            &[(0, "Arsenal"), (15, "Nott'm Forest")],
        );
        assert_eq!(
            identify(&save),
            Some(ControlledClub {
                team_id: 16,
                name: "Nott'm Forest".into()
            })
        );
        let zero = fixture(&[0], &[0], &[(0, "Arsenal")]);
        assert_eq!(identify(&zero).unwrap().team_id, 1);
    }

    #[test]
    fn refuses_missing_conflicting_or_ambiguous_data() {
        assert_eq!(identify(&fixture(&[], &[15], &[(15, "Forest")])), None);
        assert_eq!(identify(&fixture(&[15], &[], &[(15, "Forest")])), None);
        assert_eq!(
            identify(&fixture(&[15, 16], &[15], &[(15, "Forest")])),
            None
        );
        assert_eq!(
            identify(&fixture(&[15], &[15, 16], &[(15, "Forest")])),
            None
        );
        assert_eq!(identify(&fixture(&[15], &[16], &[(15, "Forest")])), None);
        assert_eq!(identify(&fixture(&[15], &[15], &[(14, "Other")])), None);
        assert_eq!(identify(&fixture(&[15], &[15], &[(15, "")])), None);
        assert_eq!(
            identify(&fixture(&[15], &[15], &[(15, "Forest"), (15, "Duplicate")])),
            None
        );
    }

    #[test]
    fn refuses_unexpected_table_shapes() {
        let mut save = fixture(&[15], &[15], &[(15, "Forest")]);
        save.tables
            .get_mut(&(0, "zdMM".into()))
            .unwrap()
            .fields
            .get_mut("mCXg")
            .unwrap()
            .depth = 17;
        assert_eq!(identify(&save), None);
        let mut save = fixture(&[15], &[15], &[(15, "Forest")]);
        save.tables
            .get_mut(&(0, "emmj".into()))
            .unwrap()
            .fields
            .get_mut("mCXg")
            .unwrap()
            .field_type = 0;
        assert_eq!(identify(&save), None);
        let mut save = fixture(&[15], &[15], &[(15, "Forest")]);
        save.tables
            .get_mut(&(1, "lyxL".into()))
            .unwrap()
            .fields
            .remove("AUsv");
        assert_eq!(identify(&save), None);
    }

    #[test]
    fn recognizes_preserved_forest_save_when_available() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../integrations/ea-fc-27/research/save-forest-test-20261019/game-resaved-validado.bin",
        );
        if !path.is_file() {
            eprintln!("Amostra histórica não disponível; teste de arquivo ignorado.");
            return;
        }
        let raw = std::fs::read(path).unwrap();
        assert_eq!(
            super::super::save::sha256_hex(&raw),
            "f899c8ab590f5cc4f4d14e2f52a7914857b985a69e6f8828c4fd0f1b16869c4c"
        );
        let save = SaveFile::parse(&raw).unwrap();
        assert_eq!(
            identify(&save),
            Some(ControlledClub {
                team_id: 16,
                name: "Nott'm Forest".into()
            })
        );
    }
}
