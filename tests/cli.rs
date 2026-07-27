use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::fs;

#[test]
fn provisions_and_lists_a_workspace() {
    let temporary = tempfile::tempdir().unwrap();
    let workspace = temporary.path().join("workspace");
    let data = temporary.path().join("data");
    let config = temporary.path().join("config");
    fs::create_dir(&workspace).unwrap();
    fs::write(
        workspace.join("chappai.yaml"),
        "version: 1\nproject:\n  name: demo\nservices:\n  api:\n    expose: true\n",
    )
    .unwrap();

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["workspace", "provision", "--no-caddy", "--path"])
        .arg(&workspace)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "api\t3000\thttp://api.default.demo.localhost",
        ));

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("default.demo\tapi\t3000"));

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["open", "api", "--print"])
        .assert()
        .success()
        .stdout("http://api.default.demo.localhost\n");

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["status", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"reachable\": false"));

    fs::remove_dir_all(&workspace).unwrap();
    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["cleanup", "--yes", "--no-caddy"])
        .assert()
        .success()
        .stdout("removed 1 workspaces and 1 services\n");
}
