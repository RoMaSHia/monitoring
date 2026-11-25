"""Мост ctypes к нативной библиотеке ядра на Rust (`stellarhub_core.dll` / `libstellarhub_core.so`).

Если скомпилированная библиотека найдена рядом с приложением или в `target/release`,
криптография Ed25519, бенчмарк памяти/CPU, замер пинга и сканирование папок выполняются в Rust.
Если библиотека ещё не собрана, все вызовы прозрачно возвращают None и используется встроенный движок.
"""
import ctypes
import json
import os
import sys
from ctypes import POINTER, c_char_p, c_double, c_int, c_size_t, c_uint16, c_uint64, c_void_p

_LIB = None
_TRIED = False


def _candidate_paths():
    names = ("stellarhub_core.dll",) if os.name == "nt" else ("libstellarhub_core.so", "libstellarhub_core.dylib")
    dirs = []
    if getattr(sys, "_MEIPASS", None):
        dirs.append(sys._MEIPASS)
        dirs.append(os.path.join(sys._MEIPASS, "stellarhub"))
    exe_dir = os.path.dirname(os.path.abspath(sys.executable))
    dirs.append(exe_dir)
    pkg_dir = os.path.dirname(os.path.abspath(__file__))
    root_dir = os.path.dirname(pkg_dir)
    dirs.extend([
        pkg_dir,
        root_dir,
        os.path.join(root_dir, "target", "release"),
        os.path.join(root_dir, "target", "debug"),
    ])
    for d in dirs:
        for n in names:
            yield os.path.join(d, n)


def _load():
    global _LIB, _TRIED
    if _TRIED:
        return _LIB
    _TRIED = True
    for path in _candidate_paths():
        if os.path.isfile(path):
            try:
                lib = ctypes.CDLL(path)
                lib.sh_version.restype = c_char_p
                lib.sh_free_string.argtypes = [c_void_p]
                lib.sh_free_string.restype = None
                lib.sh_ed25519_verify.argtypes = [c_void_p, c_size_t, c_void_p, c_size_t, c_void_p, c_size_t]
                lib.sh_ed25519_verify.restype = c_int
                lib.sh_ed25519_sign.argtypes = [c_void_p, c_size_t, c_void_p, c_size_t, c_void_p]
                lib.sh_ed25519_sign.restype = c_int
                lib.sh_ed25519_public_key.argtypes = [c_void_p, c_size_t, c_void_p]
                lib.sh_ed25519_public_key.restype = c_int
                lib.sh_bench_cpu_json.argtypes = [c_double]
                lib.sh_bench_cpu_json.restype = c_void_p
                lib.sh_bench_memory_json.argtypes = [c_double, c_size_t]
                lib.sh_bench_memory_json.restype = c_void_p
                lib.sh_bench_memory_latency_ns.argtypes = [c_size_t]
                lib.sh_bench_memory_latency_ns.restype = c_double
                lib.sh_scan_folder_json.argtypes = [c_char_p, c_size_t, c_size_t]
                lib.sh_scan_folder_json.restype = c_void_p
                lib.sh_dir_size_bytes.argtypes = [c_char_p, c_uint64, POINTER(c_uint64)]
                lib.sh_dir_size_bytes.restype = c_uint64
                lib.sh_tcp_ping_ms.argtypes = [c_char_p, c_uint16, c_uint64]
                lib.sh_tcp_ping_ms.restype = c_double
                _LIB = lib
                break
            except OSError:
                continue
    return _LIB


def is_available():
    return _load() is not None


def _take_json(ptr):
    lib = _load()
    if not ptr or lib is None:
        return None
    try:
        raw = ctypes.cast(ptr, c_char_p).value
        return json.loads(raw.decode("utf-8")) if raw else None
    except (ValueError, UnicodeDecodeError):
        return None
    finally:
        lib.sh_free_string(ptr)


def ed25519_verify(public_key, message, signature):
    lib = _load()
    if lib is None:
        return None
    if not isinstance(public_key, (bytes, bytearray)) or not isinstance(signature, (bytes, bytearray)):
        return False
    if len(public_key) != 32 or len(signature) != 64:
        return False
    msg = bytes(message)
    pub_buf = (ctypes.c_ubyte * 32).from_buffer_copy(public_key)
    sig_buf = (ctypes.c_ubyte * 64).from_buffer_copy(signature)
    msg_buf = (ctypes.c_ubyte * len(msg)).from_buffer_copy(msg) if msg else None
    return bool(lib.sh_ed25519_verify(pub_buf, 32, msg_buf, len(msg), sig_buf, 64))


def ed25519_public_key(seed):
    lib = _load()
    if lib is None or len(seed) != 32:
        return None
    seed_buf = (ctypes.c_ubyte * 32).from_buffer_copy(seed)
    out_buf = (ctypes.c_ubyte * 32)()
    if lib.sh_ed25519_public_key(seed_buf, 32, out_buf):
        return bytes(out_buf)
    return None


def ed25519_sign(seed, message):
    lib = _load()
    if lib is None or len(seed) != 32:
        return None
    msg = bytes(message)
    seed_buf = (ctypes.c_ubyte * 32).from_buffer_copy(seed)
    msg_buf = (ctypes.c_ubyte * len(msg)).from_buffer_copy(msg) if msg else None
    out_buf = (ctypes.c_ubyte * 64)()
    if lib.sh_ed25519_sign(seed_buf, 32, msg_buf, len(msg), out_buf):
        return bytes(out_buf)
    return None


def bench_memory_latency_ns(rounds=12):
    lib = _load()
    if lib is None:
        return None
    val = lib.sh_bench_memory_latency_ns(int(rounds))
    return float(val) if val > 0 else None


def bench_memory(scale=1.0, size_mb=128):
    lib = _load()
    if lib is None:
        return None
    return _take_json(lib.sh_bench_memory_json(float(scale), int(size_mb)))


def bench_cpu(scale=1.0):
    lib = _load()
    if lib is None:
        return None
    return _take_json(lib.sh_bench_cpu_json(float(scale)))


def scan_folder(path, threads=8, top_n=100):
    lib = _load()
    if lib is None:
        return None
    return _take_json(lib.sh_scan_folder_json(os.fspath(path).encode("utf-8"), int(threads), int(top_n)))


def dir_size(path, grace_secs=0):
    lib = _load()
    if lib is None:
        return None
    files = c_uint64(0)
    total = lib.sh_dir_size_bytes(os.fspath(path).encode("utf-8"), int(grace_secs), ctypes.byref(files))
    return int(total), int(files.value)


def tcp_ping_ms(host="1.1.1.1", port=443, timeout_ms=1500):
    lib = _load()
    if lib is None:
        return None
    ms = lib.sh_tcp_ping_ms(host.encode("utf-8"), int(port), int(timeout_ms))
    return round(float(ms)) if ms >= 0.0 else None
