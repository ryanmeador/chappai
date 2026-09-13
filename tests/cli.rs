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
    fs::create_dir(&config).unwrap();
    fs::write(
        config.join("config.yaml"),
        "caddy:\n  public_origin: http://{host}:8080\n",
    )
    .unwrap();
    fs::write(
        workspace.join("chappai.yaml"),
        "project:\n  name: demo\nservices:\n  api:\n    expose: true\n",
    )
    .unwrap();

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["workspace", "provision", "--no-caddy", "--path"])
        .arg(&workspace)
        .assert()
        .success()
        .stdout(predicate::str::contains("api.default.demo.localhost:8080"));

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("default.demo\tapi\t"));

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["workspace", "info", "--json", "--path"])
        .arg(&workspace)
        .assert()
        .success()
        .stdout(predicate::str::contains("\"port\":"))
        .stdout(predicate::str::contains("api.default.demo.localhost:8080"));

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["open", "api", "--print"])
        .assert()
        .success()
        .stdout("http://api.default.demo.localhost:8080\n");

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .env("CADDY_ADMIN", "http://127.0.0.1:1")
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

#[test]
fn up_provisions_before_executing_the_start_command() {
    let temporary = tempfile::tempdir().unwrap();
    let workspace = temporary.path().join("workspace");
    let data = temporary.path().join("data");
    let config = temporary.path().join("config");
    fs::create_dir(&workspace).unwrap();
    fs::write(
        workspace.join("chappai.yaml"),
        "project:\n  name: demo\nservices:\n  api: {}\nenvironment:\n  values:\n    API_PORT: ${services.api.port}\ncommands:\n  start: test -f .env && printf started > started.txt\n",
    )
    .unwrap();

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["up", "--no-caddy", "--path"])
        .arg(&workspace)
        .assert()
        .success();

    assert_eq!(
        fs::read_to_string(workspace.join("started.txt")).unwrap(),
        "started"
    );
    let contents = fs::read_to_string(workspace.join(".env")).unwrap();
    assert!(contents.starts_with("API_PORT="));
}

#[test]
fn up_without_a_start_command_has_no_provisioning_side_effects() {
    let temporary = tempfile::tempdir().unwrap();
    let workspace = temporary.path().join("workspace");
    let data = temporary.path().join("data");
    let config = temporary.path().join("config");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("chappai.yaml"), "services:\n  api: {}\n").unwrap();

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["up", "--no-caddy", "--path"])
        .arg(&workspace)
        .assert()
        .failure()
        .stderr(predicate::str::contains("commands.start is required"));

    assert!(!workspace.join(".env").exists());
    assert!(!data.join("registry.json").exists());
}

#[test]
fn installs_a_skill_without_overwriting_user_changes() {
    let temporary = tempfile::tempdir().unwrap();
    let data = temporary.path().join("data");
    let config = temporary.path().join("config");
    let skills = temporary.path().join("skills");
    let skill = skills.join("chappai-setup/SKILL.md");

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["skill", "install", "--path"])
        .arg(&skills)
        .assert()
        .success()
        .stdout(predicate::str::contains("installed"))
        .stdout(predicate::str::contains("restart OpenCode"));
    assert!(
        fs::read_to_string(&skill)
            .unwrap()
            .contains("chappai reference")
    );

    fs::write(&skill, "user change\n").unwrap();
    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["skill", "install", "--path"])
        .arg(&skills)
        .assert()
        .failure()
        .stderr(predicate::str::contains("was modified"));

    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["skill", "install", "--force", "--path"])
        .arg(&skills)
        .assert()
        .success()
        .stdout(predicate::str::contains("updated"));
    assert!(
        fs::read_to_string(skill)
            .unwrap()
            .contains("# Chappai Setup")
    );
}

#[test]
fn reference_documents_routing_and_environment_rules() {
    cargo_bin_cmd!("chappai")
        .arg("reference")
        .assert()
        .success()
        .stdout(predicate::str::contains("${services.<name>.target}"))
        .stdout(predicate::str::contains("requires expose: true"))
        .stdout(predicate::str::contains("multiple ports"))
        .stdout(predicate::str::contains("every host port"))
        .stdout(predicate::str::contains("hard-coded port"))
        .stdout(predicate::str::contains(".env.input"));

    cargo_bin_cmd!("chappai")
        .args(["env", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Regenerate the configured managed environment output",
        ));

    cargo_bin_cmd!("chappai")
        .args(["workspace", "info", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Show resolved non-secret ports, direct targets",
        ));
}
