//! Нативный исполняемый модуль StellarHub-Rust (Windows CLI + запускатель оболочки).
//! Позволяет запускать нативные тесты производительности, сканирование дисков и проверку сети
//! напрямую из скомпилированного бинарника Rust, а при запуске без аргументов открывает интерфейс StellarHub.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use stellarhub_core::{benchmark, storage, telemetry};

fn print_help() {
    println!("StellarHub Rust Core v2.1.1 (ATLAS)");
    println!("Использование:");
    println!("  StellarHub-Rust.exe --info           Показать сведения о движке Rust и потоках CPU");
    println!("  StellarHub-Rust.exe --bench          Запустить нативный бенчмарк CPU и ОЗУ на Rust");
    println!("  StellarHub-Rust.exe --scan <путь>    Быстрое многопоточное сканирование папки/диска");
    println!("  StellarHub-Rust.exe --ping           Замерить TCP-задержку до 1.1.1.1:443");
    println!("  StellarHub-Rust.exe --help           Показать эту справку");
    println!("Без аргументов: запускает графический интерфейс StellarHub.");
}

fn launch_ui() -> i32 {
    let exe_dir: PathBuf = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    // 1. Установленная или собранная рядом копия StellarHub.exe
    let gui_exe = exe_dir.join("StellarHub.exe");
    if gui_exe.is_file() {
        if let Ok(mut child) = Command::new(&gui_exe).spawn() {
            let _ = child.wait();
            return 0;
        }
    }

    // 2. Запуск из исходников через pythonw / python
    let candidates = [
        exe_dir.join("run.py"),
        exe_dir.join("..").join("..").join("run.py"),
    ];
    for script in candidates {
        if script.is_file() {
            for py in ["pythonw", "python", "python3"] {
                if let Ok(mut child) = Command::new(py).arg(&script).spawn() {
                    let _ = child.wait();
                    return 0;
                }
            }
        }
    }

    eprintln!("Не удалось найти StellarHub.exe или run.py рядом с StellarHub-Rust.");
    1
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        std::process::exit(launch_ui());
    }

    match args[0].as_str() {
        "--help" | "-h" => print_help(),
        "--info" => {
            println!("Ядро: stellarhub_core (Rust, без сторонних зависимостей)");
            println!("Логических потоков CPU: {}", telemetry::cpu_threads());
        }
        "--bench" => {
            println!("Запуск нативного бенчмарка CPU (Rust)...");
            let cpu = benchmark::bench_cpu(0.6);
            println!("CPU JSON: {}", cpu.to_json());
            println!("Запуск нативного бенчмарка памяти (Rust, 128 МБ)...");
            let mem = benchmark::bench_memory(0.6, 128);
            println!("Memory JSON: {}", mem.to_json());
        }
        "--scan" => {
            let target = args.get(1).map(|s| s.as_str()).unwrap_or(".");
            let threads = telemetry::cpu_threads().clamp(2, 16);
            let res = storage::scan_directory(Path::new(target), threads, 15);
            println!("{}", res.to_json());
        }
        "--ping" => match telemetry::tcp_ping_ms("1.1.1.1", 443, 1500) {
            Some(ms) => println!("Задержка до 1.1.1.1:443 = {:.1} мс", ms),
            None => {
                eprintln!("Не удалось подключиться к 1.1.1.1:443");
                std::process::exit(1);
            }
        },
        other => {
            eprintln!("Неизвестный аргумент: {}", other);
            print_help();
            std::process::exit(2);
        }
    }
}
