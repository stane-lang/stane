use std::process::Command;

#[test]
fn reports_the_package_version_without_loading_a_program() {
    for flag in ["--version", "-V"] {
        let result = Command::new(env!("CARGO_BIN_EXE_stane"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(
            result.stdout,
            concat!("stane ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
        );
        assert!(result.stderr.is_empty());
    }
}

#[test]
fn version_is_a_standalone_command() {
    let result = Command::new(env!("CARGO_BIN_EXE_stane"))
        .args(["--version", "unexpected.stane"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
}
