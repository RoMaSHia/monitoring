//! Быстрый многопоточный подсчёт размеров папок очистки и оценка остаточных файлов на Rust.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use crate::storage::scan_directory;

/// Подсчитывает суммарный размер файлов (в байтах) в каталоге `path`.
/// Если `grace_secs > 0`, учитываются только файлы старше указанного порога (для безопасной оценки Temp).
pub fn dir_size_bytes(path: &Path, grace_secs: u64) -> (u64, u64) {
    if !path.is_dir() {
        return (0, 0);
    }
    if grace_secs == 0 {
        let res = scan_directory(path, 4, 0);
        return (res.bytes, res.files);
    }
    let now = SystemTime::now();
    walk_with_grace(path, now, grace_secs)
}

fn walk_with_grace(path: &Path, now: SystemTime, grace_secs: u64) -> (u64, u64) {
    let mut total_bytes = 0u64;
    let mut total_files = 0u64;
    let Ok(rd) = fs::read_dir(path) else {
        return (0, 0);
    };
    for item in rd.flatten() {
        let p = item.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let (b, f) = walk_with_grace(&p, now, grace_secs);
            total_bytes += b;
            total_files += f;
        } else {
            let old_enough = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .map(|d| d.as_secs() >= grace_secs)
                .unwrap_or(false);
            if old_enough {
                total_bytes += meta.len();
                total_files += 1;
            }
        }
    }
    (total_bytes, total_files)
}

/// Нормализация имени программы/папки для сопоставления остаточных файлов.
pub fn norm_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Вычисляет уверенность совпадения имени остаточного пути с токенами программы (0–100).
pub fn leftover_score(candidate: &str, tokens: &[(&str, u32)]) -> u32 {
    let norm = norm_name(candidate);
    if norm.len() < 3 {
        return 0;
    }
    let mut best = 0u32;
    for &(tok, pts) in tokens {
        if tok.len() < 3 {
            continue;
        }
        if norm == tok {
            best = best.max(pts);
        } else if norm.contains(tok) && tok.len() >= 4 {
            best = best.max(pts.saturating_sub(10));
        }
    }
    best
}
