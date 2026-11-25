//! Нативный парсер NTFS Master File Table (MFT) на Rust.
//! Переносит побайтовый разбор записей MFT, Update Sequence Array (fixup) и data runs
//! из Python (`stellarhub/engine/ntfs.py`) в компилируемый машинный код без GIL и pickle.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

pub const F_USED: u8 = 1;
pub const F_DIR: u8 = 2;
pub const F_REPARSE: u8 = 4;
pub const F_NAMED: u8 = 8;
pub const F_CLOUD: u8 = 16;
pub const F_NOTLINK: u8 = 32;

const FA_REPARSE: u32 = 0x400;
const FA_CLOUD: u32 = 0x1000 | 0x400000;
const LINK_TAGS: [u32; 2] = [0xA0000003, 0xA000000C];
const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
const REF_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

#[derive(Debug, Clone)]
pub struct NtfsGeometry {
    pub sector_size: usize,
    pub cluster_size: usize,
    pub mft_lcn: i64,
    pub rec_size: usize,
}

#[derive(Debug, Clone)]
pub struct NtfsRecordSummary {
    pub recno: u64,
    pub base_recno: u64,
    pub flags: u8,
    pub parent: u64,
    pub size: u64,
    pub alloc: u64,
    pub mtime: u32,
    pub name: Option<String>,
}

#[inline]
fn u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
fn u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

#[inline]
fn i64_le(b: &[u8], off: usize) -> i64 {
    i64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

pub fn parse_boot_sector(b: &[u8]) -> Option<NtfsGeometry> {
    if b.len() < 0x50 || &b[3..11] != b"NTFS    " {
        return None;
    }
    let sector_size = u16_le(b, 0x0B) as usize;
    if sector_size < 512 {
        return None;
    }
    let spc_raw = b[0x0D];
    let spc = if spc_raw <= 0x80 {
        spc_raw as usize
    } else {
        1usize << (256usize - spc_raw as usize)
    };
    let cluster_size = sector_size.saturating_mul(spc);
    let mft_lcn = i64_le(b, 0x30);
    let c_raw = b[0x40] as i8;
    let rec_size = if c_raw > 0 {
        (c_raw as usize).saturating_mul(cluster_size)
    } else {
        1usize << ((-c_raw) as usize)
    };
    if rec_size < 256 || cluster_size == 0 {
        return None;
    }
    Some(NtfsGeometry {
        sector_size,
        cluster_size,
        mft_lcn,
        rec_size,
    })
}

/// Восстанавливает последние 2 байта каждого сектора записи из Update Sequence Array (USA).
/// Возвращает `false`, если запись повреждена / записывалась в момент чтения.
pub fn fixup_record(rec: &mut [u8], sector_size: usize) -> bool {
    if rec.len() < 48 || sector_size < 512 {
        return false;
    }
    let usa = u16_le(rec, 4) as usize;
    let count = u16_le(rec, 6) as usize;
    if count == 0 || usa + count * 2 > rec.len() {
        return false;
    }
    let usn0 = rec[usa];
    let usn1 = rec[usa + 1];
    for i in 1..count {
        let p = i * sector_size - 2;
        if p + 2 > rec.len() {
            break;
        }
        if rec[p] != usn0 || rec[p + 1] != usn1 {
            return false;
        }
        let q = usa + 2 * i;
        rec[p] = rec[q];
        rec[p + 1] = rec[q + 1];
    }
    true
}

pub fn parse_data_runs(attr: &[u8]) -> Vec<(Option<i64>, u64)> {
    if attr.len() < 0x22 {
        return Vec::new();
    }
    let mut p = u16_le(attr, 0x20) as usize;
    let mut out = Vec::new();
    let mut lcn: i64 = 0;
    while p < attr.len() {
        let h = attr[p];
        if h == 0 {
            break;
        }
        let ln = (h & 0x0F) as usize;
        let lo = (h >> 4) as usize;
        p += 1;
        if ln == 0 || p + ln + lo > attr.len() || ln > 8 || lo > 8 {
            break;
        }
        let mut len_buf = [0u8; 8];
        len_buf[..ln].copy_from_slice(&attr[p..p + ln]);
        let length = u64::from_le_bytes(len_buf);
        p += ln;
        if lo > 0 {
            let sign_ext = if (attr[p + lo - 1] & 0x80) != 0 {
                0xFFu8
            } else {
                0x00u8
            };
            let mut off_buf = [sign_ext; 8];
            off_buf[..lo].copy_from_slice(&attr[p..p + lo]);
            lcn = lcn.wrapping_add(i64::from_le_bytes(off_buf));
            out.push((Some(lcn), length));
        } else {
            out.push((None, length));
        }
        p += lo;
    }
    out
}

pub fn parse_record(rec: &mut [u8], recno: u64, sector_size: usize) -> Option<NtfsRecordSummary> {
    if rec.len() < 0x30 || &rec[0..4] != b"FILE" {
        return None;
    }
    let fl = u16_le(rec, 0x16);
    if (fl & 1) == 0 || !fixup_record(rec, sector_size) {
        return None;
    }

    let base_raw = u64_le(rec, 0x20) & REF_MASK;
    let mut a = u16_le(rec, 0x14) as usize;
    let end = (u32_le(rec, 0x18) as usize).min(rec.len());

    let mut name: Option<String> = None;
    let mut name_pref: u8 = 255;
    let mut parent: u64 = 0;
    let mut size: Option<u64> = None;
    let mut alloc: u64 = 0;
    let mut mtime: u32 = 0;
    let mut fa: u32 = 0;
    let mut notlink: u8 = 0;

    while a + 8 <= end {
        let attr_type = u32_le(rec, a);
        let attr_len = u32_le(rec, a + 4) as usize;
        if attr_type == 0xFFFF_FFFF || attr_len == 0 || a + attr_len > end {
            break;
        }
        let attr = &rec[a..a + attr_len];
        match attr_type {
            0x30 => {
                // $FILE_NAME (resident)
                if attr.len() >= 0x16 && attr[8] == 0 {
                    let c = u16_le(attr, 0x14) as usize;
                    if c + 0x42 <= attr.len() {
                        let ns = attr[c + 0x41];
                        let nlen = attr[c + 0x40] as usize;
                        let nend = c + 0x42 + 2 * nlen;
                        if nend <= attr.len() && (name.is_none() || (name_pref == 2 && ns != 2)) {
                            let utf16: Vec<u16> = attr[c + 0x42..nend]
                                .chunks_exact(2)
                                .map(|w| u16::from_le_bytes([w[0], w[1]]))
                                .collect();
                            name = Some(String::from_utf16_lossy(&utf16));
                            name_pref = ns;
                            parent = u64_le(attr, c) & REF_MASK;
                        }
                    }
                }
            }
            0x80 => {
                // $DATA (unnamed stream)
                if attr.len() >= 0x14 && attr[9] == 0 {
                    if attr[8] != 0 {
                        if attr.len() >= 0x38 && u64_le(attr, 0x10) == 0 {
                            alloc = u64_le(attr, 0x28);
                            size = Some(u64_le(attr, 0x30));
                        }
                    } else if attr.len() >= 0x14 {
                        size = Some(u32_le(attr, 0x10) as u64);
                    }
                }
            }
            0x10 => {
                // $STANDARD_INFORMATION
                if attr.len() >= 0x16 && attr[8] == 0 {
                    let c = u16_le(attr, 0x14) as usize;
                    if c + 0x24 <= attr.len() {
                        let ft = u64_le(attr, c + 8);
                        if ft > EPOCH_DIFF {
                            mtime = ((ft - EPOCH_DIFF) / 10_000_000).min(u32::MAX as u64) as u32;
                        }
                        fa = u32_le(attr, c + 0x20);
                    }
                }
            }
            0xC0 => {
                // $REPARSE_POINT
                if attr.len() >= 0x16 && attr[8] == 0 && u32_le(attr, 0x10) >= 4 {
                    let off = u16_le(attr, 0x14) as usize;
                    if off + 4 <= attr.len() {
                        let tag = u32_le(attr, off);
                        if !LINK_TAGS.contains(&tag) {
                            notlink = F_NOTLINK;
                        }
                    }
                }
            }
            _ => {}
        }
        a += attr_len;
    }

    let mut flags = F_USED;
    if (fl & 2) != 0 {
        flags |= F_DIR;
    }
    if (fa & FA_REPARSE) != 0 {
        flags |= F_REPARSE;
    }
    if (fa & FA_CLOUD) != 0 {
        flags |= F_CLOUD;
    }
    flags |= notlink;
    if name.is_some() {
        flags |= F_NAMED;
    }

    Some(NtfsRecordSummary {
        recno,
        base_recno: base_raw,
        flags,
        parent,
        size: size.unwrap_or(0),
        alloc,
        mtime,
        name,
    })
}

/// Разбирает сырой буфер MFT-записей и возвращает статистику (активные записи, каталоги, суммарный логический размер).
pub fn parse_mft_buffer(
    buf: &mut [u8],
    first_recno: u64,
    rec_size: usize,
    sector_size: usize,
) -> Vec<NtfsRecordSummary> {
    if rec_size == 0 {
        return Vec::new();
    }
    let count = buf.len() / rec_size;
    let mut out = Vec::with_capacity(count / 2);
    for i in 0..count {
        let off = i * rec_size;
        if let Some(rec) = parse_record(&mut buf[off..off + rec_size], first_recno + i as u64, sector_size) {
            out.push(rec);
        }
    }
    out
}

/// Читает загрузочный сектор NTFS-тома (например, `\\\\.\\C:`) и возвращает геометрию MFT.
pub fn probe_volume_geometry(volume_path: &str) -> Result<NtfsGeometry, String> {
    let mut f = File::open(volume_path).map_err(|e| e.to_string())?;
    let mut boot = [0u8; 4096];
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    f.read_exact(&mut boot).map_err(|e| e.to_string())?;
    parse_boot_sector(&boot).ok_or_else(|| "Том не является корректным NTFS".to_string())
}
