//! End-to-end checks of the compiled binary, offline (no network, no email).

use std::process::{Command, Output};

fn pricewatch(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pricewatch"))
        .args(args)
        .env_remove("MAIL_TO")
        .output()
        .expect("failed to run pricewatch")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn dry_run_offline_prints_the_report() {
    let out = pricewatch(&[
        "run",
        "--dry-run",
        "--offline",
        "--config",
        "productos.example.toml",
        "--fixtures",
        "tests/fixtures",
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Informe de precios"), "{text}");
    assert!(text.contains("METAS CUMPLIDAS"), "{text}");
    assert!(text.contains("Teclado mecánico X"), "{text}");
}

#[test]
fn offline_never_writes_state() {
    let dir = std::env::temp_dir().join(format!("pricewatch-cli-{}", std::process::id()));
    let state = dir.join("state.json");
    let out = pricewatch(&[
        "run",
        "--offline",
        "--config",
        "productos.example.toml",
        "--state",
        state.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!state.exists());
    assert!(!dir.exists());
}

#[test]
fn real_run_without_mail_settings_fails_before_touching_the_network() {
    let out = pricewatch(&[
        "run",
        "--config",
        "productos.example.toml",
        "--state",
        "target/none.json",
    ]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("MAIL_TO"), "{}", stderr(&out));
}

#[test]
fn check_offline_reports_the_extraction() {
    let out = pricewatch(&[
        "check",
        "https://ejemplo.com/producto/teclado-x",
        "--offline",
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Método: JSON-LD"), "{text}");
    assert!(text.contains("42000"), "{text}");
    assert!(text.contains("en stock"), "{text}");
}

#[test]
fn check_rejects_non_http_urls() {
    let out = pricewatch(&["check", "ftp://ejemplo.com/x", "--offline"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("http"));
}

#[test]
fn missing_config_names_the_file() {
    let out = pricewatch(&["run", "--dry-run", "--config", "no-such-file.toml"]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no-such-file.toml"),
        "{}",
        stderr(&out)
    );
}
