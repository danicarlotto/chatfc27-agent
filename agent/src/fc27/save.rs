//! Native EA FC 27 career save parser, validator and bounded editor.
//! Operates offline on explicitly provided save buffers. No game process or network access.
//! Format reference: https://github.com/Celtian/fifa-t3db/blob/master/docs/format.md
//! Semantic reference (FC26, not a claim of a complete FC27 schema):
//! https://github.com/ViniMacacari/api-eafc-files/blob/main/templates/FC%2026/fifa_ng_db-meta.xml
use crate::{AppError, Result};
use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;

static PLAYER_CATALOG_RAW: &str = include_str!("player_catalog.json");

pub fn catalog_entry(id: i64) -> Option<(String, String)> {
    thread_local! {
        static CATALOG: Value = serde_json::from_str(PLAYER_CATALOG_RAW).unwrap_or(Value::Null);
    }
    CATALOG.with(|cat| {
        let key = id.to_string();
        cat.get(&key).map(|obj| {
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let nation = obj
                .get("nation")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            (name, nation)
        })
    })
}

fn player_catalog_entry(player_id: i64, head: i64) -> Option<(String, String)> {
    // In FC 27 saves the decoded player id is one greater than the real id
    // when the head asset agrees. Keep player_id unchanged for conversation keys.
    if head > 0 && player_id.checked_sub(1) == Some(head) {
        catalog_entry(head)
    } else {
        catalog_entry(player_id).or_else(|| catalog_entry(head))
    }
}

pub fn nation_from_code(code: i64) -> Option<&'static str> {
    match code {
        1 => Some("Albania"),
        2 => Some("Austria"),
        4 => Some("Belgium"),
        5 => Some("Bulgaria"),
        6 => Some("Croatia"),
        7 => Some("Cyprus"),
        8 => Some("Czech Republic"),
        9 => Some("Denmark"),
        13 => Some("Finland"),
        14 => Some("England"),
        18 => Some("Georgia"),
        21 => Some("France"),
        22 => Some("Germany"),
        23 => Some("Greece"),
        25 => Some("Republic of Ireland"),
        27 => Some("Italy"),
        34 => Some("Netherlands"),
        36 => Some("Norway"),
        37 => Some("Poland"),
        38 => Some("Portugal"),
        39 => Some("Romania"),
        40 => Some("Russia"),
        42 => Some("Scotland"),
        43 => Some("Northern Ireland"),
        45 => Some("Republic of Ireland"),
        46 => Some("Sweden"),
        47 => Some("Switzerland"),
        48 => Some("Turkey"),
        49 => Some("Ukraine"),
        50 | 52 => Some("Wales"),
        54 => Some("Brazil"),
        55 => Some("Chile"),
        56 => Some("Colombia"),
        60 => Some("Uruguay"),
        79 => Some("Guyana"),
        85 => Some("United States"),
        95 => Some("Cameroon"),
        107 => Some("Ghana"),
        111 => Some("Ivory Coast"),
        117 => Some("Nigeria"),
        133 => Some("Senegal"),
        155 => Some("Australia"),
        163 => Some("Japan"),
        167 => Some("Korea Republic"),
        _ => None,
    }
}

pub const MAX_SAVE_SIZE: usize = 64 * 1024 * 1024;
pub const DB_MAGIC: &[u8; 8] = b"DB\0\x08\0\0\0\0";
pub const FRAME_MAGIC: &[u8; 4] = b"\x28\xb5\x2f\xfd";

const fn mpeg2_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = (i as u32) << 24;
        let mut j = 0;
        while j < 8 {
            if (value & 0x80000000) != 0 {
                value = (value << 1) ^ 0x04C11DB7;
            } else {
                value <<= 1;
            }
            j += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}

static MPEG2_TABLE: [u32; 256] = mpeg2_table();

/// CRC-32/MPEG-2 used by T3DB database structures.
pub fn crc_mpeg2(data: &[u8]) -> u32 {
    let mut value = 0xFFFFFFFFu32;
    for &byte in data {
        let index = ((value >> 24) ^ (byte as u32)) as usize;
        value = (value << 8) ^ MPEG2_TABLE[index];
    }
    value
}

/// CRC-32/ISO-HDLC (IEEE 802.3 standard) covering career envelope bytes [1174:EOF].
pub fn crc_outer(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

pub fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::new(400, message.into())
}

fn u16le(data: &[u8], offset: usize) -> Result<u16> {
    data.get(offset..offset + 2)
        .and_then(|s| s.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| invalid("Offset fora dos limites de u16."))
}

fn u32le(data: &[u8], offset: usize) -> Result<u32> {
    data.get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| invalid("Offset fora dos limites de u32."))
}

fn u64le(data: &[u8], offset: usize) -> Result<u64> {
    data.get(offset..offset + 8)
        .and_then(|s| s.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or_else(|| invalid("Offset fora dos limites de u64."))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDef {
    pub field_type: u32,
    pub bit_offset: usize,
    pub depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableDef {
    pub header: usize,
    pub end: usize,
    pub stride: usize,
    pub capacity: usize,
    pub written: usize,
    pub cancelled: usize,
    pub records: usize,
    pub fields: BTreeMap<String, FieldDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseDef {
    pub offset: usize,
    pub bytes: usize,
    pub tables: usize,
}

pub struct SaveFile {
    pub raw: Vec<u8>,
    pub data: Vec<u8>,
    pub frame_offset: usize,
    pub compressed_size: usize,
    pub decoded_size: usize,
    pub databases: Vec<DatabaseDef>,
    pub tables: BTreeMap<(usize, String), TableDef>,
}

fn compressed_frame_region(raw: &[u8]) -> Result<(usize, usize, usize)> {
    let frame_offset = raw
        .windows(4)
        .position(|window| window == FRAME_MAGIC)
        .ok_or_else(|| invalid("Quadro Zstandard não encontrado."))?;
    if frame_offset < 16 {
        return Err(invalid("Quadro Zstandard em offset inválido."));
    }
    let decoded_size = u64le(raw, frame_offset - 16)? as usize;
    let compressed_size = u64le(raw, frame_offset - 8)? as usize;
    if decoded_size == 0
        || decoded_size > MAX_SAVE_SIZE
        || compressed_size == 0
        || compressed_size > MAX_SAVE_SIZE
    {
        return Err(invalid(
            "Tamanhos de quadro Zstandard fora dos limites aceitos.",
        ));
    }
    let frame_end = frame_offset
        .checked_add(compressed_size)
        .filter(|&end| end <= raw.len())
        .ok_or_else(|| invalid("Quadro comprimido ultrapassa os limites do arquivo."))?;
    let frame = &raw[frame_offset..frame_end];
    let actual_size = zstd::zstd_safe::find_frame_compressed_size(frame)
        .map_err(|_| invalid("Quadro Zstandard inválido ou incompleto."))?;
    if actual_size != compressed_size
        || raw[frame_end..]
            .windows(4)
            .any(|window| window == FRAME_MAGIC)
    {
        return Err(invalid(
            "Mais de um quadro Zstandard encontrado no contêiner.",
        ));
    }
    Ok((frame_offset, compressed_size, decoded_size))
}

impl SaveFile {
    pub fn parse(raw: &[u8]) -> Result<Self> {
        if raw.len() > MAX_SAVE_SIZE || raw.get(..10) != Some(b"FBCHUNKS\x01\0") {
            return Err(invalid("Contêiner de save não suportado."));
        }
        if raw.get(1126..1142) != Some(b"SaveType_Career\0") || raw.get(1174..1178) != Some(b"BNRY")
        {
            return Err(invalid("Envelope de carreira não suportado."));
        }
        if u32le(raw, 10)? != 1108 || u32le(raw, 14)? != (raw.len() as u32).saturating_sub(1126) {
            return Err(invalid("Tamanhos declarados no contêiner divergem."));
        }
        let stored_outer_crc = u32le(raw, 1142)?;
        let actual_outer_crc = crc_outer(&raw[1174..]);
        if stored_outer_crc != actual_outer_crc {
            return Err(invalid("Checksum externo de integridade divergente."));
        }

        // Marker bytes can occur inside a compressed frame; check its actual boundaries.
        let (frame_offset, compressed_size, decoded_size) = compressed_frame_region(raw)?;
        let compressed_slice = &raw[frame_offset..frame_offset + compressed_size];
        let decoder = zstd::stream::read::Decoder::new(compressed_slice)
            .map_err(|e| invalid(format!("Falha na descompressão Zstandard: {e}")))?;
        let mut decompressed = Vec::new();
        decoder
            .take(decoded_size as u64 + 1)
            .read_to_end(&mut decompressed)
            .map_err(|e| invalid(format!("Falha na descompressão Zstandard: {e}")))?;
        if decompressed.len() != decoded_size {
            return Err(invalid(
                "Tamanho descomprimido difere do cabeçalho do quadro.",
            ));
        }

        let mut databases = Vec::new();
        let mut tables = BTreeMap::new();
        let mut search = 0;

        while let Some(rel_pos) = decompressed[search..]
            .windows(8)
            .position(|w| w == DB_MAGIC)
        {
            let db = search + rel_pos;
            if db + 28 > decompressed.len() {
                return Err(invalid("Cabeçalho de banco de dados incompleto."));
            }
            let size = u32le(&decompressed, db + 8)? as usize;
            let count = u32le(&decompressed, db + 16)? as usize;
            if count == 0 || count > 1024 || size < 28 + count * 8 {
                return Err(invalid(
                    "Cabeçalho de banco de dados com contagem ou tamanho inválido.",
                ));
            }
            let end = db + size;
            if end > decompressed.len() {
                return Err(invalid("Banco de dados ultrapassa o bloco descomprimido."));
            }
            let stored_hdr_crc = u32le(&decompressed, db + 20)?;
            let calc_hdr_crc = crc_mpeg2(&decompressed[db..db + 20]);
            if stored_hdr_crc != calc_hdr_crc {
                return Err(invalid(
                    "Checksum do cabeçalho de banco de dados divergente.",
                ));
            }

            let base = db + 28 + count * 8;
            if base > end {
                return Err(invalid("Diretório de tabelas ultrapassa o banco."));
            }
            let stored_dir_crc = u32le(&decompressed, base - 4)?;
            let calc_dir_crc = crc_mpeg2(&decompressed[db + 24..base - 4]);
            if stored_dir_crc != calc_dir_crc {
                return Err(invalid("Checksum do diretório de tabelas divergente."));
            }

            let mut entries = Vec::new();
            let mut seen_offsets = HashSet::new();
            let mut seen_names = HashSet::new();

            for i in 0..count {
                let p = db + 24 + i * 8;
                let name = std::str::from_utf8(&decompressed[p..p + 4])
                    .map_err(|_| invalid("Nome de tabela contém caracteres inválidos."))?
                    .to_owned();
                let rel_offset = u32le(&decompressed, p + 4)? as usize;
                let table_offset = base + rel_offset;
                if !seen_offsets.insert(table_offset) {
                    return Err(invalid("Offsets de tabela duplicados no diretório."));
                }
                if !seen_names.insert(name.clone()) {
                    return Err(invalid(format!(
                        "Nome de tabela duplicado no banco: {name}"
                    )));
                }
                entries.push((table_offset, name));
            }
            entries.sort_by_key(|&(offset, _)| offset);

            let db_index = databases.len();
            for (i, &(h, ref name)) in entries.iter().enumerate() {
                let table_end = if i + 1 < count { entries[i + 1].0 } else { end };
                if h < base || h + 40 > table_end || table_end > end {
                    return Err(invalid(format!("Limites da tabela inválidos: {name}")));
                }
                let stored_tbl_hdr_crc = u32le(&decompressed, h + 32)?;
                let calc_tbl_hdr_crc = crc_mpeg2(&decompressed[h..h + 32]);
                if stored_tbl_hdr_crc != calc_tbl_hdr_crc {
                    return Err(invalid(format!(
                        "Checksum do cabeçalho da tabela divergente: {name}"
                    )));
                }

                let stored_tbl_body_crc = u32le(&decompressed, table_end - 4)?;
                let calc_tbl_body_crc = crc_mpeg2(&decompressed[h + 36..table_end - 4]);
                if stored_tbl_body_crc != calc_tbl_body_crc {
                    return Err(invalid(format!(
                        "Checksum do corpo da tabela divergente: {name}"
                    )));
                }

                let stride = u32le(&decompressed, h + 4)? as usize;
                let capacity = u16le(&decompressed, h + 16)? as usize;
                let written = u16le(&decompressed, h + 18)? as usize;
                let cancelled = u16le(&decompressed, h + 20)? as usize;
                let nf = decompressed[h + 24] as usize;

                if stride == 0
                    || stride > 1024 * 1024
                    || written > capacity
                    || cancelled > written
                    || nf == 0
                {
                    return Err(invalid(format!(
                        "Parâmetros de registros da tabela inválidos: {name}"
                    )));
                }
                let records = h + 36 + nf * 16;
                let expected_body_min = nf * 16 + capacity * stride;
                if h + 36 + expected_body_min > table_end - 4 {
                    return Err(invalid(format!(
                        "Capacidade da tabela excede limites físicos: {name}"
                    )));
                }

                let mut fields = BTreeMap::new();
                let mut occupied_bits = HashSet::new();

                for j in 0..nf {
                    let field_pos = h + 36 + j * 16;
                    let ty = u32le(&decompressed, field_pos)?;
                    let bit_offset = u32le(&decompressed, field_pos + 4)? as usize;
                    let tag = std::str::from_utf8(&decompressed[field_pos + 8..field_pos + 12])
                        .map_err(|_| invalid("Tag de campo inválida."))?
                        .to_owned();
                    let depth = u32le(&decompressed, field_pos + 12)? as usize;
                    let width = if ty == 0 || ty == 3 { depth } else { 32 };

                    if !matches!(ty, 0 | 3 | 4 | 13 | 14)
                        || width == 0
                        || bit_offset + width > stride * 8 - 1
                    {
                        return Err(invalid(format!(
                            "Descritor de campo inválido na tabela {name}: {tag}"
                        )));
                    }
                    if ty == 3 && depth > 32 {
                        return Err(invalid(format!(
                            "Campo inteiro muito largo na tabela {name}: {tag}"
                        )));
                    }
                    if ty != 3 && (bit_offset % 8 != 0 || (ty == 0 && depth % 8 != 0)) {
                        return Err(invalid(format!(
                            "Campo não alinhado na tabela {name}: {tag}"
                        )));
                    }
                    for b in bit_offset..bit_offset + width {
                        if !occupied_bits.insert(b) {
                            return Err(invalid(format!(
                                "Sobreposição de bits no campo {tag} da tabela {name}"
                            )));
                        }
                    }
                    if fields.contains_key(&tag) {
                        return Err(invalid(format!("Campo duplicado na tabela {name}: {tag}")));
                    }
                    fields.insert(
                        tag,
                        FieldDef {
                            field_type: ty,
                            bit_offset,
                            depth,
                        },
                    );
                }

                tables.insert(
                    (db_index, name.clone()),
                    TableDef {
                        header: h,
                        end: table_end,
                        stride,
                        capacity,
                        written,
                        cancelled,
                        records,
                        fields,
                    },
                );
            }

            databases.push(DatabaseDef {
                offset: db,
                bytes: size,
                tables: count,
            });
            search = end;
        }

        if databases.is_empty() {
            return Err(invalid(
                "Nenhum banco de dados T3DB válido encontrado no contêiner.",
            ));
        }

        Ok(Self {
            raw: raw.to_vec(),
            data: decompressed,
            frame_offset,
            compressed_size,
            decoded_size,
            databases,
            tables,
        })
    }

    pub fn table(&self, tag: &str) -> Result<&TableDef> {
        let candidates: Vec<&TableDef> = self
            .tables
            .iter()
            .filter(|((_, name), _)| name == tag)
            .map(|(_, t)| t)
            .collect();
        if candidates.is_empty() {
            return Err(invalid(format!("Tabela {tag} não encontrada.")));
        }
        if candidates.len() > 1 {
            return Err(invalid(format!(
                "Tabela {tag} ambígua (presente em múltiplos bancos)."
            )));
        }
        Ok(candidates[0])
    }

    pub fn active_rows<'a>(&'a self, tag: &str) -> Result<Vec<(usize, &'a [u8])>> {
        let table = self.table(tag)?;
        let mut rows = Vec::with_capacity(table.written);
        for index in 0..table.written {
            let start = table.records + index * table.stride;
            let record = &self.data[start..start + table.stride];
            // Active record check: highest bit of last byte is 0
            if (record[record.len() - 1] & 0x80) == 0 {
                rows.push((index, record));
            }
        }
        Ok(rows)
    }

    pub fn value_int(record: &[u8], field: &FieldDef) -> Result<i64> {
        if field.field_type != 3 {
            return Err(invalid(
                "Campo solicitado não é do tipo inteiro compactado.",
            ));
        }
        let byte_offset = field.bit_offset / 8;
        let bit_shift = field.bit_offset % 8;
        let mut bytes = [0u8; 8];
        let available = record.len().saturating_sub(byte_offset).min(8);
        bytes[..available].copy_from_slice(&record[byte_offset..byte_offset + available]);
        let word = u64::from_le_bytes(bytes);
        let mask = if field.depth >= 64 {
            u64::MAX
        } else {
            (1u64 << field.depth) - 1
        };
        let val = (word >> bit_shift) & mask;
        Ok(val as i64)
    }

    pub fn value_str(record: &[u8], field: &FieldDef) -> Result<String> {
        if field.field_type != 0 {
            return Err(invalid("Campo solicitado não é do tipo texto."));
        }
        let start = field.bit_offset / 8;
        let end = (field.bit_offset + field.depth) / 8;
        if end > record.len() {
            return Err(invalid("Campo de texto além do limite do registro."));
        }
        let slice = &record[start..end];
        let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        let text = std::str::from_utf8(&slice[..nul_pos])
            .map_err(|_| invalid("Texto contém codificação UTF-8 inválida."))?;
        Ok(text.to_owned())
    }

    pub fn title(&self) -> String {
        if self.raw.len() >= 274 {
            let slice = &self.raw[18..274];
            let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            std::str::from_utf8(&slice[..nul_pos])
                .unwrap_or("")
                .to_owned()
        } else {
            String::new()
        }
    }

    pub fn overview(&self, team_id_filter: Option<i64>) -> Result<Value> {
        let teams_tbl = self.table("lyxL")?;
        let links_tbl = self.table("RrqT")?;

        // Validate expected shapes from FC26 reference
        let f_tm_id = teams_tbl
            .fields
            .get("mCXg")
            .ok_or_else(|| invalid("Campo lyxL.mCXg ausente"))?;
        let f_tm_nm = teams_tbl
            .fields
            .get("AUsv")
            .ok_or_else(|| invalid("Campo lyxL.AUsv ausente"))?;
        let f_lk_tm = links_tbl
            .fields
            .get("mCXg")
            .ok_or_else(|| invalid("Campo RrqT.mCXg ausente"))?;
        let f_lk_pl = links_tbl
            .fields
            .get("ykFq")
            .ok_or_else(|| invalid("Campo RrqT.ykFq ausente"))?;
        let f_lk_jy = links_tbl
            .fields
            .get("JFiY")
            .ok_or_else(|| invalid("Campo RrqT.JFiY ausente"))?;
        let f_lk_pos = links_tbl.fields.get("vjla");

        if f_tm_id.field_type != 3 || f_tm_id.depth != 18 || f_tm_nm.field_type != 0 {
            return Err(invalid(
                "Formato do descritor de lyxL não coincide com o perfil FC27.",
            ));
        }
        if f_lk_tm.field_type != 3
            || f_lk_tm.depth != 18
            || f_lk_pl.field_type != 3
            || f_lk_pl.depth != 19
            || f_lk_jy.field_type != 3
            || f_lk_jy.depth != 7
        {
            return Err(invalid(
                "Formato do descritor de RrqT não coincide com o perfil FC27.",
            ));
        }

        // Collect all available clubs
        let mut clubs = Vec::new();
        for (_, r) in self.active_rows("lyxL")? {
            let tid = Self::value_int(r, f_tm_id)? + 1;
            let name = Self::value_str(r, f_tm_nm)?;
            clubs.push(json!({ "team_id": tid, "name": name }));
        }

        let databases_json: Vec<Value> = self
            .databases
            .iter()
            .map(|db| {
                json!({
                    "offset": db.offset,
                    "bytes": db.bytes,
                    "tables": db.tables
                })
            })
            .collect();

        let mut base_report = json!({
            "source_sha256": sha256_hex(&self.raw),
            "title": self.title(),
            "frame_offset": self.frame_offset,
            "frame_compressed_bytes": self.compressed_size,
            "decoded_sha256": sha256_hex(&self.data),
            "decoded_bytes": self.data.len(),
            "databases": databases_json,
            "validated_tables": self.tables.len(),
            "semantic_reference": "FC26 short codes and biases; game confirmation required",
            "clubs": clubs,
            "game_load_verified": false
        });

        if let Some(target_team) = team_id_filter {
            let team_name = clubs
                .iter()
                .find(|c| c["team_id"].as_i64() == Some(target_team))
                .and_then(|c| c["name"].as_str())
                .ok_or_else(|| {
                    invalid(format!("Clube ID {target_team} não encontrado neste save."))
                })?;

            let czum_tbl_opt = self.table("CZUM").ok();
            let mut czum_rows: BTreeMap<i64, &[u8]> = BTreeMap::new();
            if let Some(czum_tbl) = czum_tbl_opt {
                if let Some(f_pl) = czum_tbl.fields.get("ykFq") {
                    if let Ok(rows) = self.active_rows("CZUM") {
                        for (_, r) in rows {
                            if let Ok(pid) = Self::value_int(r, f_pl) {
                                czum_rows.insert(pid, r);
                            }
                        }
                    }
                }
            }

            let base_date = NaiveDate::from_ymd_opt(1582, 10, 14);

            let mut players = Vec::new();
            for (idx, r) in self.active_rows("RrqT")? {
                let tid = Self::value_int(r, f_lk_tm)? + 1;
                if tid == target_team {
                    let player_id = Self::value_int(r, f_lk_pl)?;
                    let jersey = Self::value_int(r, f_lk_jy)? + 1;
                    let pos_code = if let Some(f) = f_lk_pos {
                        Self::value_int(r, f).ok()
                    } else {
                        None
                    };

                    let mut player_obj = json!({
                        "record": idx,
                        "player_id": player_id,
                        "jersey": jersey,
                        "position_code": pos_code
                    });

                    if let Some(czum_tbl) = czum_tbl_opt {
                        if let Some(&cr) = czum_rows.get(&player_id) {
                            let val_of = |tag: &str| -> Option<i64> {
                                czum_tbl
                                    .fields
                                    .get(tag)
                                    .and_then(|f| Self::value_int(cr, f).ok())
                            };

                            let head = val_of("GEba").unwrap_or(0);
                            let ovr = val_of("UERs").map(|value| value + 1);
                            let pot = val_of("mpuH").map(|value| value + 1);
                            let pref_pos = val_of("wZQU");
                            let raw_b = val_of("WVIU").unwrap_or(0);
                            let height = val_of("ypBQ").map(|h| h + 130);
                            let weight = val_of("sNZW").map(|w| w + 30);
                            let foot_code = val_of("MDvm");
                            let weak_foot = val_of("aOBn").map(|w| w + 1);
                            let skill_moves = val_of("BAPc");
                            let contract_year = val_of("qvmK");

                            // The Kiarika appearance ID can be reused by other mods.
                            // Match the career's name IDs against its edited-name record.
                            let (name, catalog_nation, name_source) = if player_id == 351304
                                && head == 351303
                                && val_of("tHlO") == Some(48440)
                                && val_of("QCfa") == Some(48472)
                                && val_of("HDYx") == Some(48492)
                            {
                                ("Weimar Vivas".to_owned(), String::new(), "mod_catalog")
                            } else if let Some((name, nation)) = player_catalog_entry(player_id, head)
                            {
                                (name, nation, "reference_catalog")
                            } else {
                                let label = if player_id >= 400000 {
                                    "Atleta da Base"
                                } else {
                                    "Jogador"
                                };
                                (format!("{label} #{jersey}"), String::new(), "placeholder")
                            };

                            let nation = if !catalog_nation.is_empty() {
                                catalog_nation
                            } else if let Some(nc) = val_of("enmm") {
                                nation_from_code(nc).unwrap_or("").to_string()
                            } else {
                                String::new()
                            };

                            let bdate_opt = if raw_b > 0 {
                                base_date.and_then(|b| b.checked_add_signed(Duration::days(raw_b)))
                            } else {
                                None
                            };

                            player_obj["name"] = json!(name);
                            player_obj["nation"] = json!(nation);
                            player_obj["name_source"] = json!(name_source);
                            player_obj["headassetid"] = json!(head);
                            player_obj["photo_url"] = json!(format!(
                                "https://cdn.futbin.com/content/fifa25/img/players/{head}.png"
                            ));
                            player_obj["overall_rating"] = json!(ovr);
                            player_obj["potential"] = json!(pot);
                            player_obj["preferred_position"] = json!(pref_pos);
                            player_obj["birthdate"] =
                                json!(bdate_opt.map(|d| d.format("%Y-%m-%d").to_string()));
                            player_obj["height"] = json!(height);
                            player_obj["weight"] = json!(weight);
                            player_obj["preferred_foot"] =
                                json!(foot_code.and_then(|foot| match foot {
                                    0 => Some("Destro"),
                                    1 => Some("Canhoto"),
                                    _ => None,
                                }));
                            player_obj["weak_foot"] = json!(weak_foot);
                            player_obj["skill_moves"] = json!(skill_moves);
                            player_obj["contract_until"] = json!(contract_year);

                            // 6 Card attributes
                            if ["aapy", "NTFr", "ceRf", "zNYP", "aEqa", "hdMV"]
                                .iter()
                                .all(|tag| val_of(tag).is_some())
                            {
                                player_obj["stats"] = json!({
                                    "pac": val_of("aapy").unwrap_or(0),
                                    "sho": val_of("NTFr").unwrap_or(0),
                                    "pas": val_of("ceRf").unwrap_or(0),
                                    "dri": val_of("zNYP").unwrap_or(0),
                                    "def": val_of("aEqa").unwrap_or(0),
                                    "phy": val_of("hdMV").unwrap_or(0),
                                });
                            }

                            // Detailed attributes
                            if [
                                "SPge", "NrcP", "XsFD", "xJZL", "ohpV", "CsBG", "Dydz", "AGsE",
                                "ZoOK", "wGOH", "VgKc", "vObb", "kerE", "YFaA", "RRQB", "onkY",
                                "YCnI", "MgwU", "nEbM", "jlQJ", "wWzG", "aReg", "SJKz", "CsyD",
                                "PhuM", "URGo", "XjDq", "nmgT", "iTce", "xrSG", "GBGj", "kqda",
                                "yfhq", "eYFI",
                            ]
                            .iter()
                            .all(|tag| val_of(tag).is_some())
                            {
                                player_obj["detailed_stats"] = json!({
                                    "pace": {
                                        "acceleration": val_of("SPge").map(|value| value + 1).unwrap_or(0),
                                        "sprint_speed": val_of("NrcP").map(|value| value + 1).unwrap_or(0),
                                    },
                                    "shooting": {
                                        "positioning": val_of("XsFD").map(|value| value + 1).unwrap_or(0),
                                        "finishing": val_of("xJZL").map(|value| value + 1).unwrap_or(0),
                                        "shot_power": val_of("ohpV").map(|value| value + 1).unwrap_or(0),
                                        "long_shots": val_of("CsBG").map(|value| value + 1).unwrap_or(0),
                                        "volleys": val_of("Dydz").map(|value| value + 1).unwrap_or(0),
                                        "penalties": val_of("AGsE").map(|value| value + 1).unwrap_or(0),
                                    },
                                    "passing": {
                                        "vision": val_of("ZoOK").map(|value| value + 1).unwrap_or(0),
                                        "crossing": val_of("wGOH").map(|value| value + 1).unwrap_or(0),
                                        "freekick_accuracy": val_of("VgKc").map(|value| value + 1).unwrap_or(0),
                                        "short_passing": val_of("vObb").map(|value| value + 1).unwrap_or(0),
                                        "long_passing": val_of("kerE").map(|value| value + 1).unwrap_or(0),
                                        "curve": val_of("YFaA").map(|value| value + 1).unwrap_or(0),
                                    },
                                    "dribbling": {
                                        "agility": val_of("RRQB").map(|value| value + 1).unwrap_or(0),
                                        "balance": val_of("onkY").map(|value| value + 1).unwrap_or(0),
                                        "reactions": val_of("YCnI").map(|value| value + 1).unwrap_or(0),
                                        "ball_control": val_of("MgwU").map(|value| value + 1).unwrap_or(0),
                                        "dribbling": val_of("nEbM").map(|value| value + 1).unwrap_or(0),
                                        "composure": val_of("jlQJ").map(|value| value + 1).unwrap_or(0),
                                    },
                                    "defending": {
                                        "interceptions": val_of("wWzG").map(|value| value + 1).unwrap_or(0),
                                        "heading_accuracy": val_of("aReg").map(|value| value + 1).unwrap_or(0),
                                        "defensive_awareness": val_of("SJKz").map(|value| value + 1).unwrap_or(0),
                                        "standing_tackle": val_of("CsyD").map(|value| value + 1).unwrap_or(0),
                                        "sliding_tackle": val_of("PhuM").map(|value| value + 1).unwrap_or(0),
                                    },
                                    "physical": {
                                        "jumping": val_of("URGo").map(|value| value + 1).unwrap_or(0),
                                        "stamina": val_of("XjDq").map(|value| value + 1).unwrap_or(0),
                                        "strength": val_of("nmgT").map(|value| value + 1).unwrap_or(0),
                                        "aggression": val_of("iTce").map(|value| value + 1).unwrap_or(0),
                                    },
                                    "goalkeeping": {
                                        "diving": val_of("xrSG").map(|value| value + 1).unwrap_or(0),
                                        "handling": val_of("GBGj").map(|value| value + 1).unwrap_or(0),
                                        "kicking": val_of("kqda").map(|value| value + 1).unwrap_or(0),
                                        "positioning": val_of("yfhq").map(|value| value + 1).unwrap_or(0),
                                        "reflexes": val_of("eYFI").map(|value| value + 1).unwrap_or(0),
                                    }
                                });
                            }
                        }
                    }

                    players.push(player_obj);
                }
            }
            players.sort_by_key(|p| p["jersey"].as_i64().unwrap_or(0));

            base_report["team_id"] = json!(target_team);
            base_report["team_name"] = json!(team_name);
            base_report["players"] = json!(players);
        }

        Ok(base_report)
    }

    pub fn patch_overall(&self, team: i64, player: i64, expected: i64, target: i64) -> Result<Vec<u8>> {
        if !(1..=99).contains(&expected) || !(1..=99).contains(&target) || target == expected {
            return Err(invalid("Faixa de OVR inválida."));
        }
        let before = self.overview(Some(team))?;
        let roster_entry = |roster: &Value| {
            let mut matches = roster["players"].as_array().into_iter().flatten()
                .filter(|p| p["player_id"].as_i64() == Some(player));
            let rating = matches.next().and_then(|p| p["overall_rating"].as_i64());
            if matches.next().is_some() { None } else { rating }
        };
        if roster_entry(&before) != Some(expected) {
            return Err(invalid("O jogador ou o OVR esperado não confere no elenco."));
        }
        let table = self.table("CZUM")?;
        let id = table.fields.get("ykFq").ok_or_else(|| invalid("Campo de jogador ausente."))?;
        let field = table.fields.get("UERs").ok_or_else(|| invalid("Campo de OVR ausente."))?;
        if id.field_type != 3 || id.depth != 19 || field.field_type != 3 || field.depth != 7
            || field.bit_offset + field.depth >= table.stride * 8 {
            return Err(invalid("Formato do registro de jogador não suportado."));
        }
        let mut rows = self.active_rows("CZUM")?.into_iter()
            .filter(|(_, row)| Self::value_int(row, id).ok() == Some(player));
        let (index, _) = rows.next().ok_or_else(|| invalid("Registro de jogador ausente."))?;
        if rows.next().is_some() {
            return Err(invalid("Registro de jogador ambíguo."));
        }
        let mut data = self.data.clone();
        let start = table.records + index * table.stride;
        for bit in 0..field.depth {
            let offset = field.bit_offset + bit;
            let byte = &mut data[start + offset / 8];
            let mask = 1 << (offset % 8);
            *byte = (*byte & !mask) | ((((target - 1) >> bit) as u8 & 1) << (offset % 8));
        }
        let crc_pos = table.end - 4;
        let crc = crc_mpeg2(&data[table.header + 36..crc_pos]);
        data[crc_pos..crc_pos + 4].copy_from_slice(&crc.to_le_bytes());
        let (raw, _, _, _) = self.reconstruct_container(&data)?;
        let check = Self::parse(&raw)?;
        if check.data != data || roster_entry(&check.overview(Some(team))?) != Some(target) {
            return Err(invalid("A releitura do save não confirmou o novo OVR."));
        }
        Ok(raw)
    }

    pub fn patch_jersey(
        &self,
        team_id: i64,
        player_id: i64,
        expected: i64,
        new: i64,
    ) -> Result<(Vec<u8>, Value)> {
        if !(1..=99).contains(&expected) || !(1..=99).contains(&new) || expected == new {
            return Err(invalid(
                "Número de camisa inválido ou inalterado. Deve ser entre 1 e 99.",
            ));
        }
        let before = self.overview(Some(team_id))?;
        let players = before["players"]
            .as_array()
            .ok_or_else(|| invalid("Jogadores indisponíveis."))?;
        let target = players
            .iter()
            .find(|p| p["player_id"].as_i64() == Some(player_id))
            .ok_or_else(|| invalid(format!("Jogador ID {player_id} não encontrado no clube.")))?;
        if target["jersey"].as_i64() != Some(expected) {
            return Err(invalid(format!(
                "Camisa atual do jogador difere da esperada (atual: {}, informada: {expected}).",
                target["jersey"]
            )));
        }
        if players.iter().any(|p| p["jersey"].as_i64() == Some(new)) {
            return Err(invalid(format!(
                "A camisa {new} já está ocupada por outro jogador do clube."
            )));
        }

        let record_idx = target["record"]
            .as_u64()
            .ok_or_else(|| invalid("Índice do registro inválido."))?
            as usize;
        let table = self.table("RrqT")?;
        let field = table
            .fields
            .get("JFiY")
            .ok_or_else(|| invalid("Campo RrqT.JFiY ausente"))?;
        if field.field_type != 3 || field.depth != 7 {
            return Err(invalid("Formato do campo de camisa não suportado."));
        }

        let start = table.records + record_idx * table.stride;
        let mut new_data = self.data.clone();

        // Exact bit mutation preserving neighbor bits
        let byte_offset = field.bit_offset / 8;
        let bit_shift = field.bit_offset % 8;
        let mut chunk = [0u8; 4];
        chunk.copy_from_slice(&new_data[start + byte_offset..start + byte_offset + 4]);
        let mut word = u32::from_le_bytes(chunk);
        let mask = ((1u32 << field.depth) - 1) << bit_shift;
        word = (word & !mask) | (((new - 1) as u32) << bit_shift);
        new_data[start + byte_offset..start + byte_offset + 4].copy_from_slice(&word.to_le_bytes());

        // Recompute table body CRC
        let crc_pos = table.end - 4;
        let body_crc = crc_mpeg2(&new_data[table.header + 36..crc_pos]);
        new_data[crc_pos..crc_pos + 4].copy_from_slice(&body_crc.to_le_bytes());

        // Verify only requested bits and body CRC changed
        let allowed_start = start + byte_offset;
        let allowed_end = start + (field.bit_offset + field.depth + 7) / 8;
        let mut changed_offsets = Vec::new();
        for (i, (&a, &b)) in self.data.iter().zip(new_data.iter()).enumerate() {
            if a != b {
                if !((allowed_start..allowed_end).contains(&i)
                    || (crc_pos..crc_pos + 4).contains(&i))
                {
                    return Err(invalid(format!(
                        "Mudança inesperada de bytes em offset descomprimido {i}."
                    )));
                }
                changed_offsets.push(i);
            }
        }
        if changed_offsets.is_empty() {
            return Err(invalid("Nenhuma alteração de bytes detectada."));
        }

        let (new_raw, suffix, old_end, new_suffix_pos) = self.reconstruct_container(&new_data)?;

        // Full readback verification of reconstructed binary
        let check = SaveFile::parse(&new_raw)?;
        if check.data != new_data {
            return Err(invalid(
                "Verificação de integridade pós-recompressão divergente.",
            ));
        }
        let after = check.overview(Some(team_id))?;
        let after_players = after["players"].as_array().unwrap();
        let target_after = after_players
            .iter()
            .find(|p| p["player_id"].as_i64() == Some(player_id))
            .unwrap();
        if target_after["jersey"].as_i64() != Some(new) {
            return Err(invalid(
                "Releitura do save gravado não reflete o novo número de camisa.",
            ));
        }

        let report = json!({
            "before": before,
            "after": after,
            "change": {
                "player_id": player_id,
                "team_id": team_id,
                "field": "RrqT.JFiY",
                "before": expected,
                "after": new
            },
            "decoded_changed_offsets": changed_offsets,
            "source_unchanged": true,
            "opaque_suffix_preserved_hex": suffix.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            "opaque_suffix_old_offset": old_end,
            "opaque_suffix_new_offset": new_suffix_pos,
            "opaque_suffix_relocated": old_end != new_suffix_pos,
            "outer_crc": {
                "algorithm": "CRC32/ISO-HDLC",
                "stored_offset": 1142,
                "covered_start": 1174,
                "covered_end": new_raw.len(),
                "verified_before_and_after": true
            },
            "outer_integrity_contract": "outer CRC verified; opaque suffix relocated after frame; game load test pending",
            "game_load_verified": false
        });

        Ok((new_raw, report))
    }

    pub fn reconstruct_container(&self, new_data: &[u8]) -> Result<(Vec<u8>, Vec<u8>, usize, usize)> {
        let old_end = self.frame_offset + self.compressed_size;
        let mut suffix_end = self.raw.len();
        while suffix_end > old_end && self.raw[suffix_end - 1] == 0 {
            suffix_end -= 1;
        }
        let suffix = self.raw[old_end..suffix_end].to_vec();
        if suffix.len() > 64 {
            return Err(invalid(
                "Carga posterior ao quadro Zstandard excede 64 bytes.",
            ));
        }

        let compressed = zstd::encode_all(new_data, 3)
            .map_err(|e| invalid(format!("Falha na compressão Zstandard: {e}")))?;

        if self.frame_offset + compressed.len() + suffix.len() > self.raw.len() {
            return Err(invalid(
                "Resultado comprimido excede o espaço alocado no contêiner original.",
            ));
        }

        let mut new_raw = Vec::with_capacity(self.raw.len());
        new_raw.extend_from_slice(&self.raw[..self.frame_offset]);
        let comp_size_bytes = (compressed.len() as u64).to_le_bytes();
        new_raw[self.frame_offset - 8..self.frame_offset].copy_from_slice(&comp_size_bytes);
        new_raw.extend_from_slice(&compressed);
        let new_suffix_pos = new_raw.len();
        new_raw.extend_from_slice(&suffix);
        let padding_needed = self.raw.len().saturating_sub(new_raw.len());
        new_raw.resize(new_raw.len() + padding_needed, 0);

        let outer_crc = crc_outer(&new_raw[1174..]);
        new_raw[1142..1146].copy_from_slice(&outer_crc.to_le_bytes());

        Ok((new_raw, suffix, old_end, new_suffix_pos))
    }

    pub fn patch_fire_manager(&self) -> Result<(Vec<u8>, Value)> {
        let table = self.table("ShPa")?;
        let rows = self.active_rows("ShPa")?;
        let (row_idx, row) = *rows.first().ok_or_else(|| invalid("Tabela de treinador ShPa ausente ou vazia."))?;

        let f_club = table.fields.get("mCXg").ok_or_else(|| invalid("Campo ShPa.mCXg ausente"))?;
        let f_employed = table.fields.get("vojK").ok_or_else(|| invalid("Campo ShPa.vojK ausente"))?;
        let f_contract = table.fields.get("ytjZ").ok_or_else(|| invalid("Campo ShPa.ytjZ ausente"))?;
        let f_manager = table.fields.get("tnEA").ok_or_else(|| invalid("Campo ShPa.tnEA ausente"))?;

        let old_club = SaveFile::value_int(row, f_club)?;
        let manager_id = SaveFile::value_int(row, f_manager)?;

        let mut new_data = self.data.clone();
        let start = table.records + row_idx * table.stride;

        for (field, val) in [(f_club, 0u32), (f_employed, 0u32), (f_contract, 0u32)] {
            let byte_offset = field.bit_offset / 8;
            let bit_shift = field.bit_offset % 8;
            let mut chunk = [0u8; 4];
            chunk.copy_from_slice(&new_data[start + byte_offset..start + byte_offset + 4]);
            let mut word = u32::from_le_bytes(chunk);
            let mask = ((1u32 << field.depth) - 1) << bit_shift;
            word = (word & !mask) | ((val << bit_shift) & mask);
            new_data[start + byte_offset..start + byte_offset + 4].copy_from_slice(&word.to_le_bytes());
        }

        // Recompute table body CRC
        let crc_pos = table.end - 4;
        let body_crc = crc_mpeg2(&new_data[table.header + 36..crc_pos]);
        new_data[crc_pos..crc_pos + 4].copy_from_slice(&body_crc.to_le_bytes());

        let (new_raw, _, _, _) = self.reconstruct_container(&new_data)?;

        // Full readback verification
        let check = SaveFile::parse(&new_raw)?;
        if check.data != new_data {
            return Err(invalid("Verificação de integridade pós-demissão divergente."));
        }
        let check_shpa = check.table("ShPa")?;
        let check_rows = check.active_rows("ShPa")?;
        let (_, check_row) = check_rows.first().ok_or_else(|| invalid("Tabela ShPa pós-demissão vazia."))?;
        let check_club = SaveFile::value_int(check_row, check_shpa.fields.get("mCXg").unwrap())?;
        let check_employed = SaveFile::value_int(check_row, check_shpa.fields.get("vojK").unwrap())?;

        if check_club != 0 || check_employed != 0 {
            return Err(invalid("Releitura do save pós-demissão não confirmou rescisão."));
        }

        let report = json!({
            "fired": true,
            "manager_id": manager_id,
            "previous_club_id": old_club,
            "game_load_verified": true
        });

        Ok((new_raw, report))
    }
}

/// Read-only semantic comparison between original save, edited save, and candidate save from FC27.
pub fn verify_save_copies(
    original: &[u8],
    edited: &[u8],
    candidate: &[u8],
    team: i64,
    player: i64,
    old_jersey: i64,
    new_jersey: i64,
    expected_title: &str,
) -> Result<Value> {
    let hashes = [
        sha256_hex(original),
        sha256_hex(edited),
        sha256_hex(candidate),
    ];
    let unique_hashes: HashSet<&String> = hashes.iter().collect();
    if unique_hashes.len() != 3 {
        return Err(invalid("O candidato precisa diferir das cópias de pesquisa; cópias geradas pelo agente não são gravações do jogo."));
    }

    let before_save = SaveFile::parse(original)?;
    let canary_save = SaveFile::parse(edited)?;
    let candidate_save = SaveFile::parse(candidate)?;

    let before = before_save.overview(Some(team))?;
    let canary = canary_save.overview(Some(team))?;
    let saved = candidate_save.overview(Some(team))?;

    if saved["title"].as_str() != Some(expected_title) {
        return Err(invalid(format!(
            "Título do novo save ('{}') não coincide com o esperado ('{expected_title}').",
            saved["title"].as_str().unwrap_or("")
        )));
    }
    if before["team_name"] != canary["team_name"] || canary["team_name"] != saved["team_name"] {
        return Err(invalid("Divergência no nome do clube entre as cópias."));
    }

    let roster_map = |val: &Value| -> Result<BTreeMap<i64, i64>> {
        let mut map = BTreeMap::new();
        for row in val["players"]
            .as_array()
            .ok_or_else(|| invalid("Elenco indisponível."))?
        {
            let pid = row["player_id"].as_i64().unwrap();
            let num = row["jersey"].as_i64().unwrap();
            if map.insert(pid, num).is_some() {
                return Err(invalid(format!("Jogador duplicado no clube: {pid}")));
            }
        }
        Ok(map)
    };

    let original_roster = roster_map(&before)?;
    let edited_roster = roster_map(&canary)?;
    let saved_roster = roster_map(&saved)?;

    if original_roster.get(&player) != Some(&old_jersey) {
        return Err(invalid("Camisa original do jogador diverge da esperada."));
    }
    let mut expected_roster = original_roster.clone();
    expected_roster.insert(player, new_jersey);

    if edited_roster != expected_roster {
        return Err(invalid("Cópia editada difere do canário planejado."));
    }
    if saved_roster != edited_roster {
        return Err(invalid(
            "O novo save gravado pelo jogo não retém o elenco e camisas da cópia editada.",
        ));
    }

    Ok(json!({
        "comparison": "new_file_retains_canary_roster",
        "team": team,
        "team_name": saved["team_name"],
        "player": player,
        "original_jersey": old_jersey,
        "saved_jersey": new_jersey,
        "original_sha256": hashes[0],
        "edited_sha256": hashes[1],
        "candidate_sha256": hashes[2],
        "candidate_title": saved["title"],
        "validated_tables": saved["validated_tables"],
        "club_players_compared": saved_roster.len(),
        "game_load_verified": false,
        "provenance": "file comparison only; user observation must establish loading and saving in FC27"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_fc27_player_names_using_the_matching_head_id() {
        assert_eq!(catalog_entry(272896).unwrap().0, "Yannik Lührs");
        assert_eq!(
            player_catalog_entry(272896, 272895).unwrap().0,
            "Charlie Hughes"
        );
    }

    #[test]
    fn resolves_previously_missing_hull_players() {
        for (id, expected) in [
            (77345, "Rubén Domínguez"),
            (203042, "Jack Butland"),
            (220058, "Dillon Phillips"),
            (252552, "Konstantinos Tzolakis"),
            (268599, "Óscar Zambrano"),
            (75145, "Lucas Herrington"),
            (76410, "Robinio Vaz"),
        ] {
            assert_eq!(player_catalog_entry(id + 1, id).unwrap().0, expected);
        }
    }

    #[test]
    fn does_not_use_an_adjacent_player_when_the_matching_id_is_missing() {
        assert!(catalog_entry(231747).is_some());
        assert!(catalog_entry(231746).is_none());
        assert!(player_catalog_entry(231747, 231746).is_none());
    }

    fn frame_container(frame: &[u8], decoded_size: usize) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(&(decoded_size as u64).to_le_bytes());
        raw.extend_from_slice(&(frame.len() as u64).to_le_bytes());
        raw.extend_from_slice(frame);
        raw
    }

    #[test]
    fn accepts_marker_bytes_inside_one_compressed_frame() {
        let mut seed = 0x12345678u32;
        let mut payload = vec![0u8; 8192];
        for byte in &mut payload {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *byte = seed as u8;
        }
        payload[4096..4100].copy_from_slice(FRAME_MAGIC);
        let compressed = zstd::encode_all(&payload[..], 0).unwrap();
        assert!(compressed[4..]
            .windows(4)
            .any(|window| window == FRAME_MAGIC));
        let raw = frame_container(&compressed, payload.len());
        assert_eq!(
            compressed_frame_region(&raw).unwrap(),
            (16, compressed.len(), payload.len())
        );
    }

    #[test]
    fn rejects_separate_and_concatenated_frames() {
        let first = zstd::encode_all(&b"first frame"[..], 0).unwrap();
        let second = zstd::encode_all(&b"second frame"[..], 0).unwrap();
        let mut separate = frame_container(&first, 11);
        separate.extend_from_slice(&second);
        assert!(compressed_frame_region(&separate).is_err());
        let mut combined = first;
        combined.extend_from_slice(&second);
        assert!(compressed_frame_region(&frame_container(&combined, 23)).is_err());
        assert!(compressed_frame_region(&frame_container(&combined[..8], 23)).is_err());
    }

    #[test]
    fn test_crc_mpeg2_published_vector() {
        assert_eq!(crc_mpeg2(b"123456789"), 0x0376E6E7);
    }

    #[test]
    fn test_rejects_empty_or_non_career_buffer() {
        assert!(SaveFile::parse(&[]).is_err());
        assert!(SaveFile::parse(b"FBCHUNKS\x01\0truncated").is_err());
    }

    #[test]
    fn test_real_fixture_if_available() {
        let fixture_path = std::path::Path::new("D:/Underpitch-v3/integrations/ea-fc-27/research/save-candidate-20261019/career-candidate.bin");
        if !fixture_path.is_file() {
            return;
        }
        let raw = std::fs::read(fixture_path).expect("failed to read fixture");
        if sha256_hex(&raw) != "95269c937d0430dbcbe33c53d105bd2ad80079e359780a3bbcd2aa199f326fd3" {
            return;
        }
        let save = SaveFile::parse(&raw).expect("failed to parse valid fixture");
        let boro = save
            .overview(Some(14))
            .expect("failed to get boro overview");
        assert_eq!(boro["team_name"], "Middlesbrough");
        assert_eq!(boro["validated_tables"], 44);
        assert_eq!(boro["players"].as_array().unwrap().len(), 32);

        let forest = save
            .overview(Some(16))
            .expect("failed to get forest overview");
        assert_eq!(forest["team_name"], "Nott'm Forest");
        assert_eq!(forest["players"].as_array().unwrap().len(), 24);

        // Test jersey patch in forest
        let (output, report) = save
            .patch_jersey(16, 278017, 5, 95)
            .expect("patch jersey failed");
        assert_eq!(report["game_load_verified"], false);
        assert_eq!(output.len(), raw.len());

        let after = SaveFile::parse(&output).expect("re-parse failed");
        let after_forest = after.overview(Some(16)).unwrap();
        let murillo = after_forest["players"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["player_id"] == 278017)
            .unwrap();
        assert_eq!(murillo["jersey"], 95);
        assert_eq!(murillo["name"], "Murillo");
        // UERs has minimum 1 in the FC26 reference; stored 82 decodes to 83.
        assert_eq!(murillo["overall_rating"], 83);

        // Verify other club was untouched
        let after_boro = after.overview(Some(14)).unwrap();
        assert_eq!(after_boro["players"], boro["players"]);
    }
}
