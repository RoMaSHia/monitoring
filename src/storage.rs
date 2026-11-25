//! Многопоточный анализатор дискового пространства на Rust (аналог WizTree / WinDirStat).
//! Обходит дерево каталогов с помощью пула рабочих потоков ОС без блокировки GIL.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Instant;

#[cfg(windows)]
const FA_REPARSE_POINT: u32 = 0x400;
#[cfg(windows)]
const FA_CLOUD: u32 = 0x1000 | 0x400000;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct BigFile {
    pub size: u64,
    pub path: String,
    pub name: String,
    pub ext: String,
}

impl Ord for BigFile {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.size
            .cmp(&other.size)
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for BigFile {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone)]
pub struct StorageScanResult {
    pub target: String,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    pub errors: u64,
    pub secs: f64,
    pub categories: HashMap<&'static str, (u64, u64)>,
    pub big_files: Vec<BigFile>,
}

pub fn classify_type(name: &str, ext: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "pagefile.sys" | "hiberfil.sys" | "swapfile.sys" | "dumpstack.log.tmp"
    ) {
        return "system";
    }
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "flv" | "m4v" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "wma" | "opus" | "aiff" => "audio",
        "jpg" | "jpeg" | "png" | "psd" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic"
        | "raw" | "cr2" | "nef" | "svg" | "ico" => "image",
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" | "iso" | "cab" => "archive",
        "exe" | "msi" | "msix" | "appx" | "dll" | "sys" | "bat" | "cmd" | "ps1" => "app",
        "pdf" | "docx" | "doc" | "xlsx" | "xls" | "pptx" | "ppt" | "md" | "txt" | "rtf"
        | "odt" | "csv" | "epub" => "doc",
        "py" | "js" | "ts" | "json" | "pyc" | "manifest" | "html" | "css" | "cpp" | "h" | "c"
        | "cs" | "java" | "go" | "rs" | "lua" | "xml" | "yml" | "yaml" | "ini" | "cfg"
        | "toml" | "map" | "jar" | "class" => "code",
        "" => "cache",
        _ => "other",
    }
}

fn should_skip_entry(meta: &fs::Metadata) -> (bool, bool) {
    // (skip_completely, is_cloud_placeholder)
    if meta.file_type().is_symlink() {
        return (true, false);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let attrs = meta.file_attributes();
        if (attrs & FA_REPARSE_POINT) != 0 && meta.is_dir() {
            return (true, false);
        }
        if (attrs & FA_CLOUD) != 0 && !meta.is_dir() {
            return (false, true);
        }
    }
    (false, false)
}

pub fn scan_directory(target: &Path, threads: usize, top_n: usize) -> StorageScanResult {
    let t0 = Instant::now();
    let threads = threads.clamp(1, 32);

    struct QueueState {
        dirs: VecDeque<PathBuf>,
        active: usize,
        closed: bool,
    }

    let queue = Mutex::new(QueueState {
        dirs: VecDeque::from([target.to_path_buf()]),
        active: 0,
        closed: false,
    });
    let cv = Condvar::new();

    struct LocalAcc {
        files: u64,
        dirs: u64,
        bytes: u64,
        errors: u64,
        cats: HashMap<&'static str, (u64, u64)>,
        heap: BinaryHeap<Reverse<BigFile>>,
    }

    let results = Mutex::new(Vec::<LocalAcc>::with_capacity(threads));

    thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut acc = LocalAcc {
                    files: 0,
                    dirs: 0,
                    bytes: 0,
                    errors: 0,
                    cats: HashMap::new(),
                    heap: BinaryHeap::new(),
                };

                loop {
                    let dir = {
                        let mut guard = queue.lock().unwrap();
                        loop {
                            if let Some(p) = guard.dirs.pop_back() {
                                guard.active += 1;
                                break Some(p);
                            }
                            if guard.active == 0 {
                                guard.closed = true;
                                cv.notify_all();
                                break None;
                            }
                            if guard.closed {
                                break None;
                            }
                            guard = cv.wait(guard).unwrap();
                        }
                    };

                    let Some(dir_path) = dir else {
                        break;
                    };
                    acc.dirs += 1;
                    let mut subdirs = Vec::new();

                    match fs::read_dir(&dir_path) {
                        Ok(rd) => {
                            for item in rd {
                                let Ok(entry) = item else {
                                    acc.errors += 1;
                                    continue;
                                };
                                let path = entry.path();
                                let Ok(meta) = fs::symlink_metadata(&path) else {
                                    acc.errors += 1;
                                    continue;
                                };
                                let (skip, cloud) = should_skip_entry(&meta);
                                if skip || cloud {
                                    continue;
                                }
                                if meta.is_dir() {
                                    subdirs.push(path);
                                } else {
                                    let sz = meta.len();
                                    acc.files += 1;
                                    acc.bytes += sz;
                                    let name = entry.file_name().to_string_lossy().into_owned();
                                    let ext = name
                                        .rsplit_once('.')
                                        .map(|(_, e)| e.to_ascii_lowercase())
                                        .unwrap_or_default();
                                    let cat = classify_type(&name, &ext);
                                    let e = acc.cats.entry(cat).or_insert((0, 0));
                                    e.0 += sz;
                                    e.1 += 1;
                                    if top_n > 0 && sz >= 1024 * 1024 {
                                        let bf = BigFile {
                                            size: sz,
                                            path: path.to_string_lossy().into_owned(),
                                            name,
                                            ext,
                                        };
                                        if acc.heap.len() < top_n {
                                            acc.heap.push(Reverse(bf));
                                        } else if let Some(min_item) = acc.heap.peek() {
                                            if sz > min_item.0.size {
                                                acc.heap.pop();
                                                acc.heap.push(Reverse(bf));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Err(_) => {
                            acc.errors += 1;
                        }
                    }

                    let mut guard = queue.lock().unwrap();
                    for sub in subdirs {
                        guard.dirs.push_back(sub);
                    }
                    guard.active -= 1;
                    cv.notify_all();
                }

                results.lock().unwrap().push(acc);
            });
        }
    });

    let mut total_files = 0u64;
    let mut total_dirs = 0u64;
    let mut total_bytes = 0u64;
    let mut total_errors = 0u64;
    let mut cats: HashMap<&'static str, (u64, u64)> = HashMap::new();
    let mut global_heap = BinaryHeap::<Reverse<BigFile>>::new();

    for acc in results.into_inner().unwrap() {
        total_files += acc.files;
        total_dirs += acc.dirs;
        total_bytes += acc.bytes;
        total_errors += acc.errors;
        for (k, (b, c)) in acc.cats {
            let e = cats.entry(k).or_insert((0, 0));
            e.0 += b;
            e.1 += c;
        }
        for item in acc.heap {
            if top_n > 0 {
                if global_heap.len() < top_n {
                    global_heap.push(item);
                } else if let Some(min_item) = global_heap.peek() {
                    if item.0.size > min_item.0.size {
                        global_heap.pop();
                        global_heap.push(item);
                    }
                }
            }
        }
    }

    let mut big_files: Vec<BigFile> = global_heap.into_iter().map(|r| r.0).collect();
    big_files.sort_by(|a, b| b.size.cmp(&a.size));

    StorageScanResult {
        target: target.to_string_lossy().into_owned(),
        files: total_files,
        dirs: total_dirs,
        bytes: total_bytes,
        errors: total_errors,
        secs: t0.elapsed().as_secs_f64(),
        categories: cats,
        big_files,
    }
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

impl StorageScanResult {
    pub fn to_json(&self) -> String {
        let mut cats_parts: Vec<String> = self
            .categories
            .iter()
            .map(|(k, (b, c))| format!("\"{}\":{{\"bytes\":{},\"files\":{}}}", k, b, c))
            .collect();
        cats_parts.sort();
        let big_parts: Vec<String> = self
            .big_files
            .iter()
            .map(|f| {
                format!(
                    "{{\"size\":{},\"name\":\"{}\",\"path\":\"{}\",\"ext\":\"{}\"}}",
                    f.size,
                    json_escape(&f.name),
                    json_escape(&f.path),
                    json_escape(&f.ext)
                )
            })
            .collect();
        format!(
            "{{\"target\":\"{}\",\"files\":{},\"dirs\":{},\"bytes\":{},\"errors\":{},\"secs\":{:.3},\"categories\":{{{}}},\"bigFiles\":[{}]}}",
            json_escape(&self.target),
            self.files,
            self.dirs,
            self.bytes,
            self.errors,
            self.secs,
            cats_parts.join(","),
            big_parts.join(",")
        )
    }
}
