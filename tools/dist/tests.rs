use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = env::temp_dir().join(format!(
            "stane dist {} {}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        fs::create_dir_all(fixture.0.join("target/release")).unwrap();
        fs::create_dir_all(fixture.0.join("examples/controls")).unwrap();
        for file in FILES {
            fs::write(fixture.0.join(file), file).unwrap();
        }
        // A placeholder never executed by these tests. Actual archives must run.
        fs::write(fixture.bin(), b"stane fixture").unwrap();
        fs::write(fixture.0.join("examples/controls/local.txt"), b"private").unwrap();
        fixture
    }

    fn bin(&self) -> PathBuf {
        self.0
            .join("target/release")
            .join(format!("stane{}", env::consts::EXE_SUFFIX))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn archive_contains_only_the_native_cli_licenses_and_locked_example() {
    let f = Fixture::new();
    let out = f.0.join("dist");
    let stem = format!("stane-{}-{}", version().unwrap(), target().unwrap());
    let name = format!("{stem}.tar.gz");
    let binary = f.bin();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    }
    package(&f.0, &out, |stage, executable, version| {
        assert_eq!(stage.file_name().unwrap(), stem.as_str());
        assert_eq!(version, super::version()?);
        assert_eq!(fs::read(stage.join(executable))?, fs::read(&binary)?);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(
                stage.join(executable).metadata()?.permissions().mode() & 0o100,
                0
            );
        }
        for file in FILES {
            assert_eq!(fs::read_to_string(stage.join(file))?, *file);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(fs::read_dir(&out).unwrap().count(), 2);
    let names = run(tar(&out).args(["-tzf", &name])).unwrap();
    let expected = std::iter::once(binary.file_name().unwrap().to_str().unwrap())
        .chain(FILES.iter().copied())
        .map(|s| format!("{stem}/{s}"))
        .collect::<Vec<_>>();
    assert_eq!(names.lines().collect::<Vec<_>>(), expected);
    let hash = digest(&out, &name).unwrap();
    assert_eq!(
        fs::read_to_string(out.join("SHA256SUMS")).unwrap(),
        format!("{hash}  {name}\n")
    );
    fs::write(out.join(&name), b"abc").unwrap();
    let changed = digest(&out, &name).unwrap();
    assert_ne!(changed, hash);
    assert_eq!(
        changed,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn refuses_existing_output_without_overwriting() {
    let f = Fixture::new();
    let sums = f.0.join("SHA256SUMS");
    fs::write(&sums, "previous").unwrap();
    assert_eq!(
        package(&f.0, &f.0, check_cli).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_to_string(sums).unwrap(), "previous");
}

#[test]
fn rejects_missing_lock_and_empty_binary_before_testing() {
    let f = Fixture::new();
    let never = |_: &Path, _: &str, _: &str| panic!("incomplete distribution");
    let lock = f.0.join("examples/controls/invoice.stane.lock");
    fs::remove_file(&lock).unwrap();
    assert!(package(&f.0, &f.0.join("missing"), never).is_err());
    fs::write(lock, "lock").unwrap();
    fs::write(f.bin(), "").unwrap();
    assert!(package(&f.0, &f.0.join("empty"), never).is_err());
}

#[test]
fn verification_failure_does_not_publish_archive_or_checksums() {
    let f = Fixture::new();
    let out = f.0.join("dist");
    let err = package(&f.0, &out, |_, _, _| {
        Err(io::Error::other("wrong decision"))
    })
    .unwrap_err();
    assert_eq!(err.to_string(), "wrong decision");
    assert!(!out.join("SHA256SUMS").exists());
    assert!(!out
        .join(format!(
            "stane-{}-{}.tar.gz",
            version().unwrap(),
            target().unwrap()
        ))
        .exists());
}
