//! Нативный установщик, CLI-инструмент и запускатель StellarHub на Rust (Windows x64).
//! - При запуске `StellarHub-Setup.exe` (или с флагом `--install`) автоматически устанавливает StellarHub на ПК.
//! - При запуске `StellarHub-Rust.exe` без аргументов открывает графический интерфейс программы.
//! - Поддерживает быстрые CLI-команды: `--info`, `--bench`, `--scan <путь>`, `--ping`.

use std::env;
#[cfg(windows)]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use stellarhub_core::{benchmark, storage, telemetry};

#[cfg(windows)]
const RELEASE_EXE_URL: &str =
    "https://github.com/RoMaSHia/monitoring/releases/latest/download/StellarHub-Setup-2.1.1.exe";
#[cfg(windows)]
const REPO_ZIP_URL: &str =
    "https://github.com/RoMaSHia/monitoring/archive/refs/heads/main.zip";

fn print_help() {
    println!("StellarHub Rust Core v2.1.1 (ATLAS)");
    println!("Использование:");
    println!("  StellarHub-Rust.exe --info           Сведения о ядре Rust и потоках CPU");
    println!("  StellarHub-Rust.exe --bench          Нативный бенчмарк CPU и ОЗУ на Rust");
    println!("  StellarHub-Rust.exe --scan <путь>    Многопоточное сканирование папки/диска");
    println!("  StellarHub-Rust.exe --ping           Замер TCP-задержки до 1.1.1.1:443");
    println!("  StellarHub-Setup.exe --install       Установка StellarHub на Windows");
    println!("  --help                               Показать эту справку");
    println!("Без аргументов: запускает StellarHub или устанавливает программу.");
}

fn find_repo_dir(exe_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        exe_dir.to_path_buf(),
        exe_dir.join(".."),
        exe_dir.join("..").join(".."),
    ];
    for dir in candidates {
        if dir.join("run.py").is_file() {
            return Some(dir);
        }
    }
    None
}

fn ensure_python_deps(repo_dir: &Path) -> bool {
    let check = Command::new("python")
        .args(["-c", "import webview, psutil, pystray, PIL"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if matches!(check, Ok(s) if s.success()) {
        return true;
    }
    println!("Установка зависимостей Python (pywebview, psutil, pystray, pillow)...");
    let req = repo_dir.join("requirements.txt");
    let status = if req.is_file() {
        Command::new("python")
            .args(["-m", "pip", "install", "--disable-pip-version-check", "-r"])
            .arg(&req)
            .status()
    } else {
        Command::new("python")
            .args([
                "-m",
                "pip",
                "install",
                "--disable-pip-version-check",
                "pywebview>=6.2",
                "psutil>=7.0",
                "pystray>=0.19",
                "pillow>=11.0",
            ])
            .status()
    };
    matches!(status, Ok(s) if s.success())
}

fn launch_from_dir(dir: &Path) -> i32 {
    let gui_exe = dir.join("StellarHub.exe");
    if gui_exe.is_file() {
        if let Ok(child) = Command::new(&gui_exe).spawn() {
            drop(child);
            return 0;
        }
    }
    let script = dir.join("run.py");
    if script.is_file() {
        if !ensure_python_deps(dir) {
            eprintln!("Не удалось установить Python-зависимости. Установите Python 3.12+ и выполните: pip install -r requirements.txt");
            pause_on_windows();
            return 1;
        }
        for py in ["pythonw", "python", "python3"] {
            if let Ok(child) = Command::new(py).arg(&script).current_dir(dir).spawn() {
                drop(child);
                return 0;
            }
        }
    }
    1
}

fn pause_on_windows() {
    #[cfg(windows)]
    {
        let _ = Command::new("cmd").args(["/c", "pause"]).status();
    }
}

#[cfg(windows)]
fn run_powershell(script: &str) -> bool {
    let status = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .status();
    matches!(status, Ok(s) if s.success())
}

#[cfg(windows)]
fn try_download_release_installer() -> Option<PathBuf> {
    let temp_dir = env::temp_dir();
    let dst = temp_dir.join("StellarHub-Setup-2.1.1.exe");
    let dst_str = dst.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "try {{ [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing -ErrorAction Stop; exit 0 }} \
         catch {{ exit 1 }}",
        RELEASE_EXE_URL, dst_str
    );
    if run_powershell(&ps) {
        if let Ok(bytes) = fs::read(&dst) {
            if bytes.len() > 100_000 && bytes.starts_with(b"MZ") {
                return Some(dst);
            }
        }
        let _ = fs::remove_file(&dst);
    }
    None
}

#[cfg(windows)]
fn install_windows() -> i32 {
    println!("====================================================");
    println!("  StellarHub v2.1.1 (RU + Rust Core) — Установка");
    println!("====================================================");
    println!();

    // 1. Если рядом уже лежит собранный StellarHub.exe, просто запускаем его
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    // 2. Пробуем скачать полный оффлайн-установщик Inno Setup из GitHub Releases
    println!("[1/4] Проверка готового установщика в GitHub Releases...");
    if let Some(setup_exe) = try_download_release_installer() {
        println!("Запуск установщика {}...", setup_exe.display());
        if let Ok(mut child) = Command::new(&setup_exe).spawn() {
            let _ = child.wait();
            return 0;
        }
    }

    // 3. Установка в %LOCALAPPDATA%\Programs\StellarHub
    let local_app = env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let install_dir = PathBuf::from(&local_app).join("Programs").join("StellarHub");
    println!("[2/4] Каталог установки: {}", install_dir.display());
    if let Err(e) = fs::create_dir_all(&install_dir) {
        eprintln!("Ошибка создания папки установки: {}", e);
        pause_on_windows();
        return 1;
    }

    // Если программа запущена не из install_dir, скачиваем свежие файлы (или копируем из локальной папки)
    if let Some(src_dir) = find_repo_dir(&exe_dir) {
        if src_dir.canonicalize().ok() != install_dir.canonicalize().ok() {
            println!("[3/4] Копирование файлов StellarHub в каталог установки...");
            let ps_copy = format!(
                "Copy-Item -Path '{}\\*' -Destination '{}' -Recurse -Force",
                src_dir.to_string_lossy().replace('\'', "''"),
                install_dir.to_string_lossy().replace('\'', "''")
            );
            let _ = run_powershell(&ps_copy);
        }
    } else {
        println!("[3/4] Загрузка StellarHub с GitHub...");
        let zip_path = env::temp_dir().join("stellarhub-main.zip");
        let ext_dir = env::temp_dir().join("stellarhub-extract");
        let ps_dl = format!(
            "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
             Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing -ErrorAction Stop; \
             if (Test-Path '{}') {{ Remove-Item '{}' -Recurse -Force }}; \
             Expand-Archive -Path '{}' -DestinationPath '{}' -Force; \
             $inner = Get-ChildItem '{}' | Select-Object -First 1; \
             Copy-Item -Path ($inner.FullName + '\\*') -Destination '{}' -Recurse -Force",
            REPO_ZIP_URL,
            zip_path.to_string_lossy().replace('\'', "''"),
            ext_dir.to_string_lossy().replace('\'', "''"),
            ext_dir.to_string_lossy().replace('\'', "''"),
            zip_path.to_string_lossy().replace('\'', "''"),
            ext_dir.to_string_lossy().replace('\'', "''"),
            ext_dir.to_string_lossy().replace('\'', "''"),
            install_dir.to_string_lossy().replace('\'', "''")
        );
        if !run_powershell(&ps_dl) {
            eprintln!("Не удалось скачать файлы с GitHub ({}). Проверьте интернет или доступность репозитория.", REPO_ZIP_URL);
            pause_on_windows();
            return 1;
        }
    }

    // 4. Проверяем наличие Python 3; при отсутствии ставим через winget
    let has_py = Command::new("python")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !has_py {
        println!("Python не найден — установка Python 3.13 через winget...");
        let _ = Command::new("winget")
            .args([
                "install",
                "-e",
                "--id",
                "Python.Python.3.13",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ])
            .status();
    }

    if !ensure_python_deps(&install_dir) {
        eprintln!("Не удалось автоматически установить зависимости Python.");
        pause_on_windows();
        return 1;
    }

    // Создаём ярлыки на Рабочем столе и в меню Пуск
    println!("[4/4] Создание ярлыков и запуск StellarHub...");
    let inst_esc = install_dir.to_string_lossy().replace('\'', "''");
    let ps_shortcut = format!(
        "$wsh = New-Object -ComObject WScript.Shell; \
         $pyw = (Get-Command pythonw -ErrorAction SilentlyContinue).Source; \
         if (-not $pyw) {{ $pyw = 'pythonw.exe' }}; \
         foreach ($dir in @($wsh.SpecialFolders('Desktop'), \"$env:APPDATA\\Microsoft\\Windows\\Start Menu\\Programs\")) {{ \
           $s = $wsh.CreateShortcut(\"$dir\\StellarHub.lnk\"); \
           $s.TargetPath = $pyw; \
           $s.Arguments = '\"{}\\run.py\"'; \
           $s.WorkingDirectory = '{}'; \
           $s.Description = 'StellarHub — Центр управления ПК'; \
           $s.Save(); \
         }}",
        inst_esc, inst_esc
    );
    let _ = run_powershell(&ps_shortcut);

    println!("Готово! Запускаю StellarHub...");
    launch_from_dir(&install_dir)
}

#[cfg(not(windows))]
fn install_windows() -> i32 {
    eprintln!("Режим --install предназначен для Windows.");
    1
}

fn launch_default() -> i32 {
    let exe_path = env::current_exe().unwrap_or_else(|_| PathBuf::from("StellarHub-Rust"));
    let exe_name = exe_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let exe_dir = exe_path
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    // Если это StellarHub-Setup.exe — сразу запускаем установку
    if exe_name.contains("setup") {
        return install_windows();
    }

    // Иначе пробуем запустить программу рядом
    if let Some(repo_dir) = find_repo_dir(&exe_dir) {
        return launch_from_dir(&repo_dir);
    }
    if exe_dir.join("StellarHub.exe").is_file() {
        return launch_from_dir(&exe_dir);
    }

    // Если StellarHub-Rust.exe скачали отдельно от остальных файлов — запускаем установщик
    install_windows()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        std::process::exit(launch_default());
    }

    match args[0].as_str() {
        "--help" | "-h" => print_help(),
        "--install" => std::process::exit(install_windows()),
        "--info" => {
            println!("Ядро: stellarhub_core v2.1.1 (Rust, без сторонних зависимостей)");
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
