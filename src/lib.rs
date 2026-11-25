//! Нативное ядро StellarHub на Rust (C-ABI библиотека `stellarhub_core`).
//! Обеспечивает криптографию Ed25519/SHA/BLAKE2b, бенчмарки CPU и памяти,
//! разбор NTFS MFT, многопоточный анализ дисков и сетевой пинг.

pub mod benchmark;
pub mod cleaner;
pub mod crypto;
pub mod ntfs;
pub mod storage;
pub mod telemetry;

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::Path;
use std::slice;

const VERSION_CSTR: &[u8] = b"2.1.1\0";

#[no_mangle]
pub extern "C" fn sh_version() -> *const c_char {
    VERSION_CSTR.as_ptr() as *const c_char
}

#[no_mangle]
pub unsafe extern "C" fn sh_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(|s| s.to_owned())
}

fn string_to_cptr(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn sh_ed25519_verify(
    pub_ptr: *const u8,
    pub_len: usize,
    msg_ptr: *const u8,
    msg_len: usize,
    sig_ptr: *const u8,
    sig_len: usize,
) -> i32 {
    if pub_ptr.is_null() || sig_ptr.is_null() || pub_len != 32 || sig_len != 64 {
        return 0;
    }
    let msg = if msg_ptr.is_null() || msg_len == 0 {
        &[][..]
    } else {
        slice::from_raw_parts(msg_ptr, msg_len)
    };
    let pub_arr: &[u8; 32] = match slice::from_raw_parts(pub_ptr, 32).try_into() {
        Ok(a) => a,
        Err(_) => return 0,
    };
    let sig_arr: &[u8; 64] = match slice::from_raw_parts(sig_ptr, 64).try_into() {
        Ok(a) => a,
        Err(_) => return 0,
    };
    if crypto::ed25519_verify(pub_arr, msg, sig_arr) {
        1
    } else {
        0
    }
}

#[no_mangle]
pub unsafe extern "C" fn sh_ed25519_public_key(
    seed_ptr: *const u8,
    seed_len: usize,
    out_pub_ptr: *mut u8,
) -> i32 {
    if seed_ptr.is_null() || out_pub_ptr.is_null() || seed_len != 32 {
        return 0;
    }
    let seed_arr: &[u8; 32] = match slice::from_raw_parts(seed_ptr, 32).try_into() {
        Ok(a) => a,
        Err(_) => return 0,
    };
    let pk = crypto::ed25519_public_key(seed_arr);
    std::ptr::copy_nonoverlapping(pk.as_ptr(), out_pub_ptr, 32);
    1
}

#[no_mangle]
pub unsafe extern "C" fn sh_ed25519_sign(
    seed_ptr: *const u8,
    seed_len: usize,
    msg_ptr: *const u8,
    msg_len: usize,
    out_sig_ptr: *mut u8,
) -> i32 {
    if seed_ptr.is_null() || out_sig_ptr.is_null() || seed_len != 32 {
        return 0;
    }
    let seed_arr: &[u8; 32] = match slice::from_raw_parts(seed_ptr, 32).try_into() {
        Ok(a) => a,
        Err(_) => return 0,
    };
    let msg = if msg_ptr.is_null() || msg_len == 0 {
        &[][..]
    } else {
        slice::from_raw_parts(msg_ptr, msg_len)
    };
    let sig = crypto::ed25519_sign(seed_arr, msg);
    std::ptr::copy_nonoverlapping(sig.as_ptr(), out_sig_ptr, 64);
    1
}

#[no_mangle]
pub extern "C" fn sh_bench_cpu_json(scale: f64) -> *mut c_char {
    let res = benchmark::bench_cpu(scale);
    string_to_cptr(res.to_json())
}

#[no_mangle]
pub extern "C" fn sh_bench_memory_json(scale: f64, size_mb: usize) -> *mut c_char {
    let res = benchmark::bench_memory(scale, size_mb);
    string_to_cptr(res.to_json())
}

#[no_mangle]
pub extern "C" fn sh_bench_memory_latency_ns(rounds: usize) -> f64 {
    benchmark::measure_memory_latency_ns(rounds)
}

#[no_mangle]
pub extern "C" fn sh_scan_folder_json(
    path_ptr: *const c_char,
    threads: usize,
    top_n: usize,
) -> *mut c_char {
    let Some(path_str) = cstr_to_string(path_ptr) else {
        return std::ptr::null_mut();
    };
    let res = storage::scan_directory(Path::new(&path_str), threads.max(1), top_n);
    string_to_cptr(res.to_json())
}

#[no_mangle]
pub unsafe extern "C" fn sh_dir_size_bytes(
    path_ptr: *const c_char,
    grace_secs: u64,
    out_files: *mut u64,
) -> u64 {
    let Some(path_str) = cstr_to_string(path_ptr) else {
        return 0;
    };
    let (bytes, files) = cleaner::dir_size_bytes(Path::new(&path_str), grace_secs);
    if !out_files.is_null() {
        *out_files = files;
    }
    bytes
}

#[no_mangle]
pub unsafe extern "C" fn sh_ntfs_parse_packed(
    buf_ptr: *mut u8,
    buf_len: usize,
    first_recno: u64,
    rec_size: usize,
    sector_size: usize,
    out_flags: *mut u8,
    out_parent: *mut u64,
    out_size: *mut u64,
    out_alloc: *mut u64,
    out_mtime: *mut u32,
) -> u64 {
    if buf_ptr.is_null()
        || rec_size == 0
        || buf_len < rec_size
        || out_flags.is_null()
        || out_parent.is_null()
        || out_size.is_null()
        || out_alloc.is_null()
        || out_mtime.is_null()
    {
        return 0;
    }
    let count = buf_len / rec_size;
    let buf = slice::from_raw_parts_mut(buf_ptr, count * rec_size);
    let fl_out = slice::from_raw_parts_mut(out_flags, count);
    let par_out = slice::from_raw_parts_mut(out_parent, count);
    let sz_out = slice::from_raw_parts_mut(out_size, count);
    let al_out = slice::from_raw_parts_mut(out_alloc, count);
    let mt_out = slice::from_raw_parts_mut(out_mtime, count);

    let mut active = 0u64;
    for i in 0..count {
        let off = i * rec_size;
        if let Some(rec) =
            ntfs::parse_record(&mut buf[off..off + rec_size], first_recno + i as u64, sector_size)
        {
            fl_out[i] = rec.flags;
            par_out[i] = rec.parent;
            sz_out[i] = rec.size;
            al_out[i] = rec.alloc;
            mt_out[i] = rec.mtime;
            active += 1;
        }
    }
    active
}

#[no_mangle]
pub extern "C" fn sh_tcp_ping_ms(
    host_ptr: *const c_char,
    port: u16,
    timeout_ms: u64,
) -> f64 {
    let host = cstr_to_string(host_ptr).unwrap_or_else(|| "1.1.1.1".to_string());
    telemetry::tcp_ping_ms(&host, port, timeout_ms).unwrap_or(-1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn test_sha256_and_blake2b() {
        let h256 = crypto::sha256(b"abc");
        assert_eq!(
            h256,
            hex_decode("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
                .as_slice()
        );
        let h512 = crypto::sha512(b"abc");
        assert_eq!(
            &h512[..12],
            hex_decode("ddaf35a193617abacc417349").as_slice()
        );
        let b2 = crypto::blake2b_512(b"");
        assert_eq!(
            &b2[..12],
            hex_decode("786a02f742015903c6c6fd85").as_slice()
        );
    }

    #[test]
    fn test_ed25519_rfc8032_vector1() {
        let sk: [u8; 32] = hex_decode(
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        )
        .try_into()
        .unwrap();
        let pk_expected: [u8; 32] = hex_decode(
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        )
        .try_into()
        .unwrap();
        let sig_expected: [u8; 64] = hex_decode(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        )
        .try_into()
        .unwrap();

        let pk = crypto::ed25519_public_key(&sk);
        assert_eq!(pk, pk_expected);
        let sig = crypto::ed25519_sign(&sk, b"");
        assert_eq!(sig, sig_expected);
        assert!(crypto::ed25519_verify(&pk_expected, b"", &sig_expected));
        assert!(!crypto::ed25519_verify(&pk_expected, b"x", &sig_expected));
    }

    #[test]
    fn test_lz_roundtrip() {
        let data = b"StellarHub Rust Engine 2026 StellarHub Rust Engine 2026!";
        let comp = benchmark::lz_compress_block(data);
        let decomp = benchmark::lz_decompress_block(&comp, data.len());
        assert_eq!(decomp.as_slice(), data);
    }
}
