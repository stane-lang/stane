//! Build a native CLI archive from a trusted, clean checkout. Run at its root
//! after cargo build --release --locked --offline. No upload or signing step.
#![forbid(unsafe_code)]

use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

const FILES: &[&str] = &[
    "LICENSE",
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "examples/controls/finance.stane",
    "examples/controls/invoice.stane",
    "examples/controls/invoice.stane.lock",
    "examples/controls/invoice.txt",
];

fn target() -> io::Result<&'static str> {
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Ok("x86_64-unknown-linux-gnu")
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "msvc"
    )) {
        Ok("x86_64-pc-windows-msvc")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Ok("aarch64-apple-darwin")
    } else {
        Err(io::Error::other("unsupported native distribution target"))
    }
}

fn version() -> io::Result<&'static str> {
    include_str!("../../Cargo.toml")
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .filter(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
        })
        .ok_or_else(|| io::Error::other("invalid package version"))
}

fn run(command: &mut Command) -> io::Result<String> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{:?} failed with {}: {}",
            command.get_program(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn digest(dir: &Path, name: &str) -> io::Result<String> {
    let output = if cfg!(windows) {
        run(Command::new("certutil.exe")
            .current_dir(dir)
            .args(["-hashfile", name, "SHA256"]))?
    } else if cfg!(target_os = "macos") {
        run(Command::new("shasum")
            .current_dir(dir)
            .args(["-a", "256", name]))?
    } else {
        run(Command::new("sha256sum").current_dir(dir).arg(name))?
    };
    // Windows includes localised text before and after the digest.
    let mut hashes = output
        .split_ascii_whitespace()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    match (hashes.next(), hashes.next()) {
        (Some(hash), None) => Ok(hash.to_ascii_lowercase()),
        _ => Err(io::Error::other("expected one SHA-256 digest")),
    }
}

fn check_cli(stage: &Path, executable: &str, version: &str) -> io::Result<()> {
    let path = stage.join(executable).canonicalize()?;
    let actual = run(Command::new(&path).current_dir(stage).arg("--version"))?;
    if actual.trim_end() != format!("stane {version}") {
        return Err(io::Error::other("CLI version differs from Cargo.toml"));
    }
    let decision = run(Command::new(&path).current_dir(stage).args([
        "eval",
        "examples/controls/invoice.stane",
        "ReviewInvoice",
        "examples/controls/invoice.txt",
    ]))?;
    if decision.trim_end() != "Decision.Reject(Reason.InvalidAmount)" {
        return Err(io::Error::other("packaged one-penny check failed"));
    }
    Ok(())
}

fn copy(source: &Path, dest: &Path) -> io::Result<()> {
    let meta = source.symlink_metadata()?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(io::Error::other(format!(
            "expected a nonempty regular file at {}",
            source.display()
        )));
    }
    fs::copy(source, dest)?;
    // Keep workspace timestamps out of the archive.
    File::options()
        .write(true)
        .open(dest)?
        .set_modified(std::time::UNIX_EPOCH)
}

fn tar(dir: &Path) -> Command {
    let mut tar = Command::new("tar");
    tar.current_dir(dir)
        .env_remove("TAR_OPTIONS")
        .env("COPYFILE_DISABLE", "1");
    tar
}

fn package(
    root: &Path,
    out: &Path,
    check: impl FnOnce(&Path, &str, &str) -> io::Result<()>,
) -> io::Result<()> {
    let version = version()?;
    let stem = format!("stane-{version}-{}", target()?);
    let executable = format!("stane{}", env::consts::EXE_SUFFIX);
    let archive = format!("{stem}.tar.gz");
    fs::create_dir(out)?;
    let work = out.join(".work");
    let stage = work.join(&stem);
    fs::create_dir_all(stage.join("examples/controls"))?;
    copy(
        &root.join("target/release").join(&executable),
        &stage.join(&executable),
    )?;
    for file in FILES {
        copy(&root.join(file), &stage.join(file))?;
    }
    // Explicit members keep unrelated files and directory metadata out.
    let mut create = tar(&work);
    if cfg!(target_os = "linux") {
        create.args([
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "--format=ustar",
        ]);
    }
    create
        .args(["-czf", &archive])
        .arg(format!("{stem}/{executable}"));
    for file in FILES {
        create.arg(format!("{stem}/{file}"));
    }
    run(&mut create)?;
    // Smoke-test the extracted product, without the original staging files.
    fs::remove_dir_all(&stage)?;
    let hash = digest(&work, &archive)?;
    run(tar(&work).args(["-xzf", &archive]))?;
    check(&stage, &executable, version)?;
    if digest(&work, &archive)? != hash {
        return Err(io::Error::other("archive changed during verification"));
    }
    let mut sums = File::create_new(work.join("SHA256SUMS"))?;
    writeln!(sums, "{hash}  {archive}")?;
    sums.sync_all()?;
    drop(sums);
    fs::rename(work.join(&archive), out.join(&archive))?;
    fs::rename(work.join("SHA256SUMS"), out.join("SHA256SUMS"))?;
    fs::remove_dir_all(work)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [out] = args.as_slice() else {
        return Err(io::Error::other("usage: stane-dist NEW_DIRECTORY"));
    };
    package(Path::new("."), Path::new(out), check_cli)
}

#[cfg(test)]
mod tests;
