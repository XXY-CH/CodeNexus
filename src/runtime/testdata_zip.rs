//! Self-contained, zero-dependency ZIP archive reader (Store + RFC 1951 Deflate)
//! and writer (Store + IEEE CRC-32) for teacher testdata `.zip` import/export.
//! Enforces strict entry-count, uncompressed-size, and path-traversal limits.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Result, Subtask, TestCase};

const MAX_ZIP_ENTRIES: usize = 512;
const MAX_UNCOMPRESSED_TOTAL: usize = 16 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct ParsedTestdataZip {
    pub cases: Vec<TestCase>,
    pub subtasks: Vec<Subtask>,
    pub paired_files: Vec<String>,
    pub warnings: Vec<String>,
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn write_zip_entries(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let offset = out.len() as u32;
        let checksum = crc32(data);
        let size = data.len() as u32;

        // Local File Header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&0u16.to_le_bytes()); // method: Store
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        out.extend_from_slice(&checksum.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central Directory Header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        central.extend_from_slice(&0u16.to_le_bytes()); // method: Store
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x5421u16.to_le_bytes());
        central.extend_from_slice(&checksum.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    // End of Central Directory (EOCD)
    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

pub fn build_testdata_zip(
    cases: &[TestCase],
    subtasks: &[Subtask],
    config_json: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let mut owned: Vec<(String, Vec<u8>)> = Vec::with_capacity(cases.len() * 2 + 2);
    for (idx, case) in cases.iter().enumerate() {
        let num = idx + 1;
        owned.push((format!("{num}.in"), case.input.as_bytes().to_vec()));
        owned.push((format!("{num}.out"), case.expected.as_bytes().to_vec()));
    }
    if !subtasks.is_empty() {
        owned.push((
            "subtasks.json".to_owned(),
            serde_json::to_vec_pretty(subtasks)?,
        ));
    }
    if let Some(cfg) = config_json {
        owned.push(("config.json".to_owned(), cfg.to_vec()));
    }
    let refs: Vec<(&str, &[u8])> = owned
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    Ok(write_zip_entries(&refs))
}

fn read_u16(data: &[u8], off: usize) -> Result<u16> {
    let slice = data
        .get(off..off + 2)
        .ok_or("unexpected end of ZIP archive")?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32> {
    let slice = data
        .get(off..off + 4)
        .ok_or("unexpected end of ZIP archive")?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn extract_raw_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    if bytes.len() < 22 {
        return Err("invalid ZIP archive: too small".into());
    }
    let min_pos = bytes.len().saturating_sub(22 + 65535);
    let mut eocd_pos = None;
    for pos in (min_pos..=bytes.len() - 22).rev() {
        if bytes[pos..pos + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment_len = usize::from(read_u16(bytes, pos + 20)?);
            if pos + 22 + comment_len == bytes.len() {
                eocd_pos = Some(pos);
                break;
            }
        }
    }
    let eocd = eocd_pos.ok_or("invalid ZIP archive: missing end-of-central-directory record")?;
    let entry_count = usize::from(read_u16(bytes, eocd + 10)?);
    if entry_count > MAX_ZIP_ENTRIES {
        return Err("ZIP archive exceeds maximum entry limit (512)".into());
    }
    let cd_size = usize::try_from(read_u32(bytes, eocd + 12)?)?;
    let cd_offset = usize::try_from(read_u32(bytes, eocd + 16)?)?;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or("invalid ZIP central directory bounds")?;
    if cd_end > bytes.len() {
        return Err("invalid ZIP central directory offset".into());
    }

    let mut pos = cd_offset;
    let mut total_uncompressed: usize = 0;
    let mut files = Vec::new();
    for _ in 0..entry_count {
        if pos + 46 > cd_end || read_u32(bytes, pos)? != 0x0201_4b50 {
            return Err("corrupted ZIP central directory entry".into());
        }
        let method = read_u16(bytes, pos + 10)?;
        let expected_crc = read_u32(bytes, pos + 16)?;
        let comp_size = usize::try_from(read_u32(bytes, pos + 20)?)?;
        let uncomp_size = usize::try_from(read_u32(bytes, pos + 24)?)?;
        let name_len = usize::from(read_u16(bytes, pos + 28)?);
        let extra_len = usize::from(read_u16(bytes, pos + 30)?);
        let comment_len = usize::from(read_u16(bytes, pos + 32)?);
        let local_offset = usize::try_from(read_u32(bytes, pos + 42)?)?;
        let name_end = pos + 46 + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_end {
            return Err("corrupted ZIP entry header bounds".into());
        }
        let name = std::str::from_utf8(&bytes[pos + 46..name_end])
            .map_err(|_| "ZIP contains non-UTF-8 file path")?
            .replace('\\', "/");
        pos = next_pos;

        if name.ends_with('/') {
            continue;
        }
        if name.starts_with('/')
            || name.contains('\0')
            || name.split('/').any(|seg| seg == "..")
        {
            return Err("ZIP contains unsafe file path".into());
        }
        if name.starts_with("__MACOSX/")
            || name
                .rsplit('/')
                .next()
                .is_some_and(|base| base.starts_with('.'))
        {
            continue;
        }
        if uncomp_size > MAX_ENTRY_BYTES {
            return Err("ZIP entry exceeds maximum single-file size (4 MiB)".into());
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncomp_size)
            .ok_or("ZIP uncompressed size overflow")?;
        if total_uncompressed > MAX_UNCOMPRESSED_TOTAL {
            return Err("ZIP total uncompressed size exceeds 16 MiB limit".into());
        }

        if local_offset + 30 > bytes.len() || read_u32(bytes, local_offset)? != 0x0403_4b50 {
            return Err("corrupted ZIP local file header".into());
        }
        let l_name_len = usize::from(read_u16(bytes, local_offset + 26)?);
        let l_extra_len = usize::from(read_u16(bytes, local_offset + 28)?);
        let data_start = local_offset + 30 + l_name_len + l_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or("ZIP data range overflow")?;
        if data_end > bytes.len() {
            return Err("ZIP entry data truncated".into());
        }
        let compressed = &bytes[data_start..data_end];
        let content = match method {
            0 => {
                if comp_size != uncomp_size {
                    return Err("ZIP stored entry size mismatch".into());
                }
                compressed.to_vec()
            }
            8 => inflate_raw(compressed, uncomp_size.min(MAX_ENTRY_BYTES))?,
            _ => return Err("unsupported ZIP compression method (only Store and Deflate are supported)".into()),
        };
        if content.len() != uncomp_size {
            return Err("ZIP decompressed size mismatch".into());
        }
        if crc32(&content) != expected_crc {
            return Err("ZIP CRC-32 checksum mismatch".into());
        }
        files.push((name, content));
    }
    Ok(files)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SubtasksFile {
    List(Vec<Subtask>),
    Wrapped { subtasks: Vec<Subtask> },
}

fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut parts = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let num = s[start..i].parse::<u64>().unwrap_or(u64::MAX);
            parts.push((0, num, s[start..i].to_owned()));
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_digit() {
                i += 1;
            }
            parts.push((1, 0, s[start..i].to_ascii_lowercase()));
        }
    }
    parts
}

pub fn parse_testdata_zip(bytes: &[u8]) -> Result<ParsedTestdataZip> {
    let entries = extract_raw_zip(bytes)?;
    let mut inputs: BTreeMap<String, String> = BTreeMap::new();
    let mut outputs: BTreeMap<String, String> = BTreeMap::new();
    let mut subtasks: Vec<Subtask> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for (path, data) in entries {
        let base = path.rsplit('/').next().unwrap_or(&path);
        if base.eq_ignore_ascii_case("subtasks.json") {
            let parsed: SubtasksFile = serde_json::from_slice(&data)
                .map_err(|_| "invalid subtasks.json in ZIP archive")?;
            subtasks = match parsed {
                SubtasksFile::List(v) => v,
                SubtasksFile::Wrapped { subtasks } => subtasks,
            };
            continue;
        }
        if base.eq_ignore_ascii_case("config.json") {
            continue;
        }
        let Some((stem, ext)) = path.rsplit_once('.') else {
            continue;
        };
        let ext_lower = ext.to_ascii_lowercase();
        if !matches!(ext_lower.as_str(), "in" | "out" | "ans") {
            continue;
        }
        let text = String::from_utf8(data)
            .map_err(|_| format!("test file '{path}' must be valid UTF-8"))?;
        if text.contains('\0') {
            return Err(format!("test file '{path}' contains NUL byte").into());
        }
        let normalized = text.replace("\r\n", "\n");
        if ext_lower == "in" {
            inputs.insert(stem.to_owned(), normalized);
        } else {
            outputs.insert(stem.to_owned(), normalized);
        }
    }

    let mut stems: Vec<String> = inputs
        .keys()
        .filter(|stem| outputs.contains_key(*stem))
        .cloned()
        .collect();
    stems.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)).then_with(|| a.cmp(b)));

    for stem in inputs.keys() {
        if !outputs.contains_key(stem) {
            warnings.push(format!("{stem}.in (missing .out/.ans)"));
        }
    }
    for stem in outputs.keys() {
        if !inputs.contains_key(stem) {
            warnings.push(format!("{stem}.out/.ans (missing .in)"));
        }
    }
    if stems.is_empty() {
        return Err("ZIP archive contains no paired .in/.out (or .ans) test cases".into());
    }
    let mut cases = Vec::with_capacity(stems.len());
    for stem in &stems {
        cases.push(TestCase {
            input: inputs.remove(stem).unwrap_or_default(),
            expected: outputs.remove(stem).unwrap_or_default(),
        });
    }
    super::subtasks::validate_subtasks(&subtasks, cases.len())?;
    Ok(ParsedTestdataZip {
        cases,
        subtasks,
        paired_files: stems,
        warnings,
    })
}

// ─── Minimal RFC 1951 Deflate (Inflate) Decoder ──────────────────────────
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn read_bits(&mut self, n: u8) -> Result<u32> {
        while self.bit_count < n {
            let b = *self
                .data
                .get(self.pos)
                .ok_or("unexpected end of deflate stream")?;
            self.pos += 1;
            self.bit_buf |= u32::from(b) << self.bit_count;
            self.bit_count += 8;
        }
        let mask = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let val = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_count -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_count % 8;
        self.bit_buf >>= drop;
        self.bit_count -= drop;
    }

    fn read_aligned_bytes(&mut self, count: usize) -> Result<Vec<u8>> {
        self.align_byte();
        let mut out = Vec::with_capacity(count);
        while out.len() < count && self.bit_count >= 8 {
            out.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
        }
        let rem = count - out.len();
        if rem > 0 {
            let slice = self
                .data
                .get(self.pos..self.pos + rem)
                .ok_or("unexpected end of stored deflate block")?;
            out.extend_from_slice(slice);
            self.pos += rem;
        }
        Ok(out)
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn from_lengths(lengths: &[u8]) -> Result<Self> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err("invalid Huffman code length".into());
            }
            if len > 0 {
                counts[usize::from(len)] += 1;
            }
        }
        let mut offsets = [0usize; 16];
        let mut total = 0usize;
        for bits in 1..=15 {
            offsets[bits] = total;
            total += usize::from(counts[bits]);
        }
        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[usize::from(len)];
                symbols[idx] = sym as u16;
                offsets[usize::from(len)] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: usize = 0;
        for bits in 1..=15 {
            code |= reader.read_bits(1)? as i32;
            let count = i32::from(self.counts[bits]);
            if code - count < first {
                return Ok(self.symbols[index + (code - first) as usize]);
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid Huffman code in deflate stream".into())
    }
}

fn inflate_raw(input: &[u8], max_out: usize) -> Result<Vec<u8>> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut reader = BitReader::new(input);
    let mut out = Vec::new();
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                let hdr = reader.read_aligned_bytes(4)?;
                let len = u16::from_le_bytes([hdr[0], hdr[1]]);
                let nlen = u16::from_le_bytes([hdr[2], hdr[3]]);
                if len != !nlen {
                    return Err("corrupted stored deflate block".into());
                }
                if out.len() + usize::from(len) > max_out {
                    return Err("deflate stream exceeds uncompressed limit".into());
                }
                let block = reader.read_aligned_bytes(usize::from(len))?;
                out.extend_from_slice(&block);
            }
            1 | 2 => {
                let (litlen_tree, dist_tree) = if btype == 1 {
                    let mut ll = [0u8; 288];
                    ll[..144].fill(8);
                    ll[144..256].fill(9);
                    ll[256..280].fill(7);
                    ll[280..288].fill(8);
                    let dist = [5u8; 32];
                    (Huffman::from_lengths(&ll)?, Huffman::from_lengths(&dist)?)
                } else {
                    let hlit = reader.read_bits(5)? as usize + 257;
                    let hdist = reader.read_bits(5)? as usize + 1;
                    let hclen = reader.read_bits(4)? as usize + 4;
                    let mut cl_lens = [0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = reader.read_bits(3)? as u8;
                    }
                    let cl_tree = Huffman::from_lengths(&cl_lens)?;
                    let total = hlit + hdist;
                    let mut lengths = Vec::with_capacity(total);
                    while lengths.len() < total {
                        let sym = cl_tree.decode(&mut reader)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths
                                    .last()
                                    .ok_or("invalid deflate repeat code")?;
                                let repeat = reader.read_bits(2)? as usize + 3;
                                for _ in 0..repeat {
                                    lengths.push(prev);
                                }
                            }
                            17 => {
                                let repeat = reader.read_bits(3)? as usize + 3;
                                lengths.resize(lengths.len() + repeat, 0);
                            }
                            18 => {
                                let repeat = reader.read_bits(7)? as usize + 11;
                                lengths.resize(lengths.len() + repeat, 0);
                            }
                            _ => return Err("invalid code-length symbol in deflate".into()),
                        }
                        if lengths.len() > total {
                            return Err("deflate code-length table overflow".into());
                        }
                    }
                    (
                        Huffman::from_lengths(&lengths[..hlit])?,
                        Huffman::from_lengths(&lengths[hlit..])?,
                    )
                };

                loop {
                    let sym = litlen_tree.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= max_out {
                            return Err("deflate stream exceeds uncompressed limit".into());
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let len_idx = usize::from(sym - 257);
                        if len_idx >= LEN_BASE.len() {
                            return Err("invalid deflate length symbol".into());
                        }
                        let length = usize::from(LEN_BASE[len_idx])
                            + reader.read_bits(LEN_EXTRA[len_idx])? as usize;
                        let dist_sym = usize::from(dist_tree.decode(&mut reader)?);
                        if dist_sym >= DIST_BASE.len() {
                            return Err("invalid deflate distance symbol".into());
                        }
                        let dist = usize::from(DIST_BASE[dist_sym])
                            + reader.read_bits(DIST_EXTRA[dist_sym])? as usize;
                        if dist == 0 || dist > out.len() {
                            return Err("invalid deflate back-reference distance".into());
                        }
                        if out.len() + length > max_out {
                            return Err("deflate stream exceeds uncompressed limit".into());
                        }
                        for _ in 0..length {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err("invalid deflate block type".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_build_and_parse_testdata_zip_natural_order() {
        let cases: Vec<TestCase> = (1..=10)
            .map(|i| TestCase {
                input: format!("{i} {i}\n"),
                expected: format!("{}\n", i * 2),
            })
            .collect();
        let subtasks = vec![
            Subtask {
                case_count: 4,
                score_basis_points: 4000,
                depends_on: vec![],
            },
            Subtask {
                case_count: 6,
                score_basis_points: 6000,
                depends_on: vec![0],
            },
        ];
        let zip = build_testdata_zip(&cases, &subtasks, Some(b"{\"io_mode\":\"file\"}")).unwrap();
        let parsed = parse_testdata_zip(&zip).unwrap();
        assert_eq!(parsed.cases, cases);
        assert_eq!(parsed.subtasks, subtasks);
        assert_eq!(parsed.paired_files[0], "1");
        assert_eq!(parsed.paired_files[1], "2");
        assert_eq!(parsed.paired_files[9], "10");
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn inflate_fixed_and_dynamic_deflate_payload() {
        // Raw deflate of "hello hello hello hello!\n" (Python zlib.compressobj(wbits=-15))
        let deflated = [
            0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x15, 0xb9, 0x00,
        ];
        let out = inflate_raw(&deflated, 1024).unwrap();
        assert_eq!(out, b"hello hello hello hello!\n");
    }

    #[test]
    fn rejects_path_traversal_entries() {
        let bad = write_zip_entries(&[("../evil.in", b"1"), ("../evil.out", b"1")]);
        assert!(parse_testdata_zip(&bad).is_err());
    }
}
