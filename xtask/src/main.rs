use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

const BIN_NAME: &str = "b-clash";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("release") => build_release(&args.collect::<Vec<_>>()),
        Some("-h" | "--help") | None => {
            eprintln!("Usage: cargo release [cargo build args...]");
            Ok(())
        }
        Some(other) => Err(format!("unknown xtask subcommand: {other}")),
    }
}

fn build_release(extra_args: &[String]) -> Result<(), String> {
    let root = workspace_root()?;
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    let mut command = Command::new(&cargo);
    command
        .current_dir(&root)
        .args(["build", "--release", "--locked"])
        .args(extra_args);
    let status = command
        .status()
        .map_err(|error| format!("failed to run cargo build: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build exited with {status}"));
    }

    let binary = release_binary_path(&root, extra_args);
    if !binary.is_file() {
        return Err(format!("release binary not found at {}", binary.display()));
    }

    compress_with_upx(&binary)
}

fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "failed to locate workspace root".to_owned())
}

fn release_binary_path(root: &Path, extra_args: &[String]) -> PathBuf {
    let mut path = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let target = arg_value(extra_args, "--target");
    if let Some(triple) = target {
        path.push(triple);
    }
    let profile = arg_value(extra_args, "--profile").unwrap_or("release");
    path.push(profile);

    let suffix = match target {
        Some(triple) if triple.contains("windows") => ".exe",
        Some(_) => "",
        None => env::consts::EXE_SUFFIX,
    };
    path.push(format!("{BIN_NAME}{suffix}"));
    path
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let prefix = format!("{flag}=");
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == flag {
            return iter.next().map(String::as_str);
        }
        if let Some(value) = arg.strip_prefix(&prefix) {
            return Some(value);
        }
    }
    None
}

fn compress_with_upx(binary: &Path) -> Result<(), String> {
    // 已压缩过的产物在增量无变更重跑时跳过，避免 upx 返回非零退出码。
    match Command::new("upx")
        .arg("-l")
        .arg(binary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => {
            eprintln!(
                "info: {} is already compressed with UPX, skipping",
                binary.display()
            );
            return Ok(());
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            eprintln!("warning: upx not found in PATH, skipping binary compression");
            return Ok(());
        }
        Err(error) => return Err(format!("failed to invoke upx: {error}")),
    }

    let before = fs::metadata(binary)
        .map_err(|error| format!("failed to stat {}: {error}", binary.display()))?
        .len();

    let status = match Command::new("upx").arg("-9").arg(binary).status() {
        Ok(status) => status,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            eprintln!("warning: upx not found in PATH, skipping binary compression");
            return Ok(());
        }
        Err(error) => return Err(format!("failed to invoke upx: {error}")),
    };
    if !status.success() {
        return Err(format!("upx exited with {status}"));
    }

    let after = fs::metadata(binary)
        .map_err(|error| format!("failed to stat {}: {error}", binary.display()))?
        .len();
    let ratio = if before > 0 {
        after as f64 * 100.0 / before as f64
    } else {
        100.0
    };
    eprintln!(
        "info: UPX compressed {}: {} -> {} ({ratio:.1}%)",
        binary.display(),
        format_bytes(before),
        format_bytes(after),
    );
    Ok(())
}

fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}
