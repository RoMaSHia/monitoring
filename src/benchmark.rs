//! Нативные высокопроизводительные бенчмарки CPU и памяти (ОЗУ) на Rust.
//! Исправляет две ошибки оригинального Python-движка:
//! 1. Синхронизация предсозданных потоков через `std::sync::Barrier` выносит создание потоков за пределы таймера.
//! 2. Измерение задержки ОЗУ (pointer chasing) выполняется в машинном коде без накладных расходов интерпретатора Python.

use core::hint::black_box;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use crate::crypto::{blake2b_512, sha256};

const MB: usize = 1 << 20;

#[derive(Debug, Clone)]
pub struct CpuBenchResult {
    pub sha256_st: f64,
    pub blake2b_st: f64,
    pub compress_st: f64,
    pub decompress_st: f64,
    pub sha256_mt: f64,
    pub blake2b_mt: f64,
    pub compress_mt: f64,
    pub decompress_mt: f64,
    pub threads: usize,
    pub secs: f64,
}

impl CpuBenchResult {
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\"single\":{{\"sha256\":{:.1},\"blake2b\":{:.1},\"zlib_c\":{:.1},\"zlib_d\":{:.1}}},",
                "\"multi\":{{\"sha256\":{:.1},\"blake2b\":{:.1},\"zlib_c\":{:.1},\"zlib_d\":{:.1}}},",
                "\"threads\":{},\"secs\":{:.2}}}"
            ),
            self.sha256_st,
            self.blake2b_st,
            self.compress_st,
            self.decompress_st,
            self.sha256_mt,
            self.blake2b_mt,
            self.compress_mt,
            self.decompress_mt,
            self.threads,
            self.secs
        )
    }
}

#[derive(Debug, Clone)]
pub struct MemoryBenchResult {
    pub copy_gbps: f64,
    pub read_gbps: f64,
    pub write_gbps: f64,
    pub latency_ns: f64,
    pub size_mb: usize,
    pub threads: usize,
    pub secs: f64,
}

impl MemoryBenchResult {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"copy\":{:.2},\"read\":{:.2},\"write\":{:.2},\"latency\":{:.1},\"sizeMb\":{},\"threads\":{},\"secs\":{:.2}}}",
            self.copy_gbps,
            self.read_gbps,
            self.write_gbps,
            self.latency_ns,
            self.size_mb,
            self.threads,
            self.secs
        )
    }
}

/// Детерминированный буфер с реалистичной структурой данных для тестов хеширования и сжатия.
fn make_bench_buffer(size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size);
    let mut seed: u64 = 0x9e3779b97f4a7c15;
    let pattern = b"StellarHub-Benchmark-Payload-2026-ATLAS-0123456789ABCDEF-";
    while out.len() < size {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let take = ((seed >> 32) as usize % 24) + 12;
        let start = (seed as usize) % pattern.len();
        for i in 0..take {
            if out.len() >= size {
                break;
            }
            let b = pattern[(start + i) % pattern.len()] ^ ((seed >> ((i % 4) * 8)) as u8 & 0x0f);
            out.push(b);
        }
    }
    out
}

/// Быстрое детерминированное LZ-сжатие блоков (использует хеш-таблицу совпадений 4-байтных окон).
pub fn lz_compress_block(src: &[u8]) -> Vec<u8> {
    if src.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(src.len() + 16);
    let mut table = [u32::MAX; 4096];
    let mut i = 0usize;
    let mut lit_start = 0usize;

    while i + 4 <= src.len() {
        let v = u32::from_le_bytes([src[i], src[i + 1], src[i + 2], src[i + 3]]);
        let h = ((v.wrapping_mul(2654435761)) >> 20) as usize & 4095;
        let prev = table[h] as usize;
        table[h] = i as u32;

        if prev < i && i - prev <= 65535 && src[prev..prev + 4] == src[i..i + 4] {
            let mut mlen = 4usize;
            while i + mlen < src.len() && mlen < 255 && src[prev + mlen] == src[i + mlen] {
                mlen += 1;
            }
            if i > lit_start {
                let mut lp = lit_start;
                while lp < i {
                    let chunk = (i - lp).min(127);
                    out.push(chunk as u8);
                    out.extend_from_slice(&src[lp..lp + chunk]);
                    lp += chunk;
                }
            }
            let dist = (i - prev) as u16;
            out.push(0x80 | ((mlen - 4) as u8 & 0x7f));
            out.extend_from_slice(&dist.to_le_bytes());
            i += mlen.min(131);
            lit_start = i;
        } else {
            i += 1;
        }
    }
    if lit_start < src.len() {
        let mut lp = lit_start;
        while lp < src.len() {
            let chunk = (src.len() - lp).min(127);
            out.push(chunk as u8);
            out.extend_from_slice(&src[lp..lp + chunk]);
            lp += chunk;
        }
    }
    out
}

pub fn lz_decompress_block(src: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() {
        let tag = src[i];
        i += 1;
        if tag & 0x80 == 0 {
            let len = tag as usize;
            if i + len > src.len() {
                break;
            }
            out.extend_from_slice(&src[i..i + len]);
            i += len;
        } else {
            if i + 2 > src.len() {
                break;
            }
            let mlen = ((tag & 0x7f) as usize) + 4;
            let dist = u16::from_le_bytes([src[i], src[i + 1]]) as usize;
            i += 2;
            if dist == 0 || dist > out.len() {
                break;
            }
            for _ in 0..mlen {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
    out
}

fn measure_single_kernel<F>(buf_bytes: usize, min_secs: f64, mut op: F) -> f64
where
    F: FnMut(),
{
    let deadline = Duration::from_secs_f64(min_secs);
    let t0 = Instant::now();
    let mut iters = 0usize;
    loop {
        op();
        iters += 1;
        if iters >= 2 && t0.elapsed() >= deadline {
            break;
        }
    }
    let dt = t0.elapsed().as_secs_f64().max(1e-6);
    (iters as f64) * (buf_bytes as f64) / (MB as f64) / dt
}

fn measure_multi_kernel<F>(threads: usize, buf_bytes: usize, min_secs: f64, op_factory: F) -> f64
where
    F: Fn() + Send + Sync,
{
    let start_bar = Arc::new(Barrier::new(threads + 1));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let counts = Arc::new(
        (0..threads)
            .map(|_| std::sync::atomic::AtomicUsize::new(0))
            .collect::<Vec<_>>(),
    );

    let mut total_iters = 0usize;
    let dt = thread::scope(|s| {
        for tid in 0..threads {
            let sb = Arc::clone(&start_bar);
            let df = Arc::clone(&done);
            let cnt = &counts[tid];
            let f = &op_factory;
            s.spawn(move || {
                sb.wait();
                let mut local = 0usize;
                while !df.load(std::sync::atomic::Ordering::Relaxed) {
                    f();
                    local += 1;
                }
                cnt.store(local, std::sync::atomic::Ordering::Relaxed);
            });
        }
        start_bar.wait();
        let t0 = Instant::now();
        thread::sleep(Duration::from_secs_f64(min_secs));
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        let elapsed = t0.elapsed().as_secs_f64();
        elapsed
    });

    for c in counts.iter() {
        total_iters += c.load(std::sync::atomic::Ordering::Relaxed);
    }
    (total_iters as f64) * (buf_bytes as f64) / (MB as f64) / dt.max(1e-6)
}

pub fn bench_cpu(scale: f64) -> CpuBenchResult {
    let t_start = Instant::now();
    let scale = scale.clamp(0.1, 3.0);
    let min_secs = 0.45 * scale;
    let threads = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .max(1);

    let buf = make_bench_buffer(MB);
    let compressed = lz_compress_block(&buf);

    let sha256_st = measure_single_kernel(buf.len(), min_secs, || {
        black_box(sha256(&buf));
    });
    let blake2b_st = measure_single_kernel(buf.len(), min_secs, || {
        black_box(blake2b_512(&buf));
    });
    let compress_st = measure_single_kernel(buf.len(), min_secs, || {
        black_box(lz_compress_block(&buf));
    });
    let decompress_st = measure_single_kernel(buf.len(), min_secs, || {
        black_box(lz_decompress_block(&compressed, buf.len()));
    });

    let sha256_mt = measure_multi_kernel(threads, buf.len(), min_secs, || {
        black_box(sha256(&buf));
    });
    let blake2b_mt = measure_multi_kernel(threads, buf.len(), min_secs, || {
        black_box(blake2b_512(&buf));
    });
    let compress_mt = measure_multi_kernel(threads, buf.len(), min_secs, || {
        black_box(lz_compress_block(&buf));
    });
    let decompress_mt = measure_multi_kernel(threads, buf.len(), min_secs, || {
        black_box(lz_decompress_block(&compressed, buf.len()));
    });

    CpuBenchResult {
        sha256_st,
        blake2b_st,
        compress_st,
        decompress_st,
        sha256_mt,
        blake2b_mt,
        compress_mt,
        decompress_mt,
        threads,
        secs: t_start.elapsed().as_secs_f64(),
    }
}

/// Замер пропускной способности ОЗУ в GB/s с предсозданными потоками (без оверхеда создания потоков в таймере).
fn bench_memory_op(total_bytes: usize, threads: usize, reps: usize, mode: u8) -> f64 {
    let slice_len = ((total_bytes / threads) & !4095).max(4096);
    let aligned_total = slice_len * threads;

    let mut a = vec![0x5Au8; aligned_total];
    let mut b = vec![0xA5u8; aligned_total];
    // Принудительный commit всех страниц памяти до начала замера
    black_box(a.as_ptr());
    black_box(b.as_ptr());

    let start_bar = Arc::new(Barrier::new(threads + 1));
    let end_bar = Arc::new(Barrier::new(threads + 1));
    let mut best_gbps = 0.0f64;

    let a_addr = a.as_mut_ptr() as usize;
    let b_addr = b.as_mut_ptr() as usize;

    thread::scope(|s| {
        for tid in 0..threads {
            let sb = Arc::clone(&start_bar);
            let eb = Arc::clone(&end_bar);
            let off = tid * slice_len;
            s.spawn(move || {
                let pa = (a_addr + off) as *mut u8;
                let pb = (b_addr + off) as *mut u8;
                for _ in 0..reps {
                    sb.wait();
                    unsafe {
                        match mode {
                            0 => {
                                // copy: a -> b
                                std::ptr::copy_nonoverlapping(pa, pb, slice_len);
                                black_box(pb);
                            }
                            1 => {
                                // read: потоковое чтение по 8 байт с накоплением суммы
                                let words = std::slice::from_raw_parts(pa as *const u64, slice_len / 8);
                                let mut acc0 = 0u64;
                                let mut acc1 = 0u64;
                                let mut acc2 = 0u64;
                                let mut acc3 = 0u64;
                                let mut i = 0usize;
                                while i + 4 <= words.len() {
                                    acc0 = acc0.wrapping_add(*words.get_unchecked(i));
                                    acc1 = acc1.wrapping_add(*words.get_unchecked(i + 1));
                                    acc2 = acc2.wrapping_add(*words.get_unchecked(i + 2));
                                    acc3 = acc3.wrapping_add(*words.get_unchecked(i + 3));
                                    i += 4;
                                }
                                black_box(acc0 ^ acc1 ^ acc2 ^ acc3);
                            }
                            _ => {
                                // write: заполнение памяти
                                std::ptr::write_bytes(pb, 0x3C, slice_len);
                                black_box(pb);
                            }
                        }
                    }
                    eb.wait();
                }
            });
        }

        for _ in 0..reps {
            start_bar.wait();
            let t0 = Instant::now();
            end_bar.wait();
            let dt = t0.elapsed().as_secs_f64().max(1e-9);
            let gbps = (aligned_total as f64) / dt / 1e9;
            if gbps > best_gbps {
                best_gbps = gbps;
            }
        }
    });

    best_gbps
}

/// Строит случайный цикл по строкам кэша длиной 64 байта для зависимой цепочки чтений (pointer chasing).
fn build_chase_cycle(nbytes: usize, seed: u64) -> Vec<usize> {
    let lines = (nbytes / 64).max(16);
    let stride = 64 / std::mem::size_of::<usize>();
    let mut buf = vec![0usize; lines * stride];
    let mut order: Vec<usize> = (0..lines).collect();
    let mut rng = seed;
    for i in (1..lines).rev() {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let j = (rng as usize) % (i + 1);
        order.swap(i, j);
    }
    for i in 0..lines {
        let cur = order[i] * stride;
        let next = order[(i + 1) % lines] * stride;
        buf[cur] = next;
    }
    buf
}

#[inline(never)]
fn run_chase(buf: &[usize], steps: usize) -> f64 {
    let mut idx = 0usize;
    let ptr = buf.as_ptr();
    let t0 = Instant::now();
    unsafe {
        for _ in 0..steps {
            idx = *ptr.add(idx);
        }
    }
    black_box(idx);
    (t0.elapsed().as_secs_f64() * 1e9) / (steps as f64)
}

/// Нативный замер латентности DRAM (в наносекундах) за вычетом L1-кэша.
pub fn measure_memory_latency_ns(rounds: usize) -> f64 {
    let rounds = rounds.clamp(4, 36);
    let big = build_chase_cycle(64 * MB, 7);
    let small = build_chase_cycle(16 * 1024, 13);
    // Прогрев
    black_box(run_chase(&small, 10_000));
    black_box(run_chase(&big, 10_000));

    let mut diffs = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let l1 = run_chase(&small, 200_000);
        let dram = run_chase(&big, 200_000);
        diffs.push((dram - l1).max(1.0));
    }
    diffs.sort_by(|a, b| a.total_cmp(b));
    diffs[diffs.len() / 2]
}

pub fn bench_memory(scale: f64, size_mb: usize) -> MemoryBenchResult {
    let t_start = Instant::now();
    let scale = scale.clamp(0.1, 3.0);
    let size_mb = size_mb.clamp(32, 512);
    let total_bytes = size_mb * MB;
    let threads = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    let reps = ((8.0 * scale).round() as usize).max(3);
    let rounds = ((12.0 * scale).round() as usize).max(4);

    let copy_gbps = bench_memory_op(total_bytes, threads, reps, 0);
    let read_gbps = bench_memory_op(total_bytes, threads, reps, 1);
    let write_gbps = bench_memory_op(total_bytes, threads, reps, 2);
    let latency_ns = measure_memory_latency_ns(rounds);

    MemoryBenchResult {
        copy_gbps,
        read_gbps,
        write_gbps,
        latency_ns,
        size_mb,
        threads,
        secs: t_start.elapsed().as_secs_f64(),
    }
}
