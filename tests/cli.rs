use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;

fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn env_keys_lists_only_names_before_provisioning() {
    let temporary = tempfile::tempdir().unwrap();
    let workspace = temporary.path();
    let data = workspace.join("data");
    let run = |args: &[&str]| {
        cargo_bin_cmd!()
            .current_dir(workspace)
            .env("CHAPPAI_DATA_DIR", &data)
            .args(args)
            .assert()
    };

    let source = concat!(
        "# COMMENT=hidden\r\n",
        "export Z_PORT = 3000\r\n",
        "SECRET=\"first line\r\n",
        "SECRET_FRAGMENT=second line\r\n",
        "last line\"\r\n",
        "A_PORT=4000\r\n",
        "A_PORT=4001\r\n",
    );
    fs::write(workspace.join(".env.input"), source).unwrap();
    run(&["env", "keys"])
        .success()
        .stdout("A_PORT\nSECRET\nZ_PORT\n")
        .stderr("");
    assert!(!workspace.join(".env").exists());
    assert!(!data.exists());
    assert_eq!(
        fs::read_to_string(workspace.join(".env.input")).unwrap(),
        source
    );

    fs::write(
        workspace.join("chappai.yaml"),
        "services:\n  api: {}\nenvironment:\n  output: dev.env\n  input: seed.env\n",
    )
    .unwrap();
    fs::write(workspace.join("seed.env"), "SEED_PORT=5000\n").unwrap();
    run(&["env", "keys"]).success().stdout("SEED_PORT\n");
    let output = workspace.join("dev.env");
    fs::write(&output, "OUTPUT_PORT=6000\n").unwrap();
    run(&["env", "keys", "--path", "."])
        .success()
        .stdout("OUTPUT_PORT\n");
    run(&[
        "env",
        "--data-dir",
        "data",
        "--config-dir",
        "config",
        "keys",
    ])
    .success()
    .stdout("OUTPUT_PORT\n");

    let malformed = "VISIBLE=5000\nSECRET=\"unterminated\nSECRET_FRAGMENT=hidden\n";
    fs::write(&output, malformed).unwrap();
    run(&["env", "keys"])
        .failure()
        .stdout("")
        .stderr(predicate::str::contains("unterminated multiline value"))
        .stderr(predicate::str::contains("SECRET").not());
    assert_eq!(fs::read_to_string(&output).unwrap(), malformed);

    fs::write(&output, "VISIBLE=5000\nSECRET=`first\nFRAGMENT=last`\n").unwrap();
    run(&["env", "keys"])
        .failure()
        .stdout("")
        .stderr("error: unsupported dotenv value syntax on line 2\n");

    fs::write(
        &output,
        "VISIBLE=5000\nSECRET=\"prefix\"'first line\nTOKEN_FRAGMENT=inside # '\n",
    )
    .unwrap();
    run(&["env", "keys"])
        .failure()
        .stdout("")
        .stderr("error: unsupported dotenv value syntax on line 2\n");

    run(&["env", "--reset-from-main", "keys"]).failure();
}

#[cfg(unix)]
#[test]
fn env_keys_rejects_named_pipes_as_local_sources() {
    for name in [".env", ".env.input"] {
        let workspace = tempfile::tempdir().unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(workspace.path().join(name))
                .status()
                .unwrap()
                .success()
        );
        cargo_bin_cmd!()
            .current_dir(workspace.path())
            .args(["env", "keys"])
            .timeout(std::time::Duration::from_secs(2))
            .assert()
            .code(1)
            .stdout("")
            .stderr("error: could not read the workspace environment source\n");
    }
}

#[test]
fn linked_worktree_seeds_and_explicitly_resets_its_environment_from_main() {
    let temporary = tempfile::tempdir().unwrap();
    let main = temporary.path().join("main checkout");
    let linked = temporary.path().join("linked checkout");
    let data = temporary.path().join("data");
    let config = temporary.path().join("config");
    fs::create_dir(&main).unwrap();
    let main_config = "services:\n  api: {}\nenvironment:\n  output: .env.dev\n";
    let linked_config = concat!(
        "services:\n  api: {}\nenvironment:\n  values:\n",
        "    API_PORT: ${services.api.port}\n",
        "    SQLITE_PATH: ${workspace.root}/data/dev.sqlite\n",
    );
    fs::write(main.join("chappai.yaml"), main_config).unwrap();
    fs::write(main.join(".gitignore"), ".env\n.env.dev\n").unwrap();
    fs::write(main.join(".env.input"), "OPENAI_API_KEY=fallback\n").unwrap();
    git(&main, &["init", "-b", "trunk"]);
    git(&main, &["add", "chappai.yaml", ".gitignore", ".env.input"]);
    git(
        &main,
        &[
            "-c",
            "user.name=Chappai Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "Initial commit",
        ],
    );
    git(
        &main,
        &["worktree", "add", "-b", "task", linked.to_str().unwrap()],
    );
    fs::write(linked.join("chappai.yaml"), linked_config).unwrap();
    let main_env = main.join(".env.dev");
    let linked_env = linked.join(".env");
    let initial = "# personal settings\nOPENAI_API_KEY='test key'\nAPI_PORT=1\n";
    fs::write(&main_env, initial).unwrap();

    let run = |path: &Path, args: &[&str]| {
        cargo_bin_cmd!("chappai")
            .arg("--data-dir")
            .arg(&data)
            .arg("--config-dir")
            .arg(&config)
            .args(args)
            .arg("--path")
            .arg(path)
            .assert()
    };
    run(&linked, &["env", "keys"])
        .success()
        .stdout("API_PORT\nOPENAI_API_KEY\n");
    assert!(!linked_env.exists());
    let provision = &["workspace", "provision", "--no-caddy"];
    run(&linked, provision).success();
    let seeded = fs::read_to_string(&linked_env).unwrap();
    assert!(seeded.starts_with("# personal settings\nOPENAI_API_KEY='test key'\n"));
    assert!(!seeded.contains("API_PORT=1\n"));
    let port = seeded
        .lines()
        .find(|line| line.starts_with("API_PORT="))
        .unwrap();
    assert!(seeded.contains(&format!(
        "SQLITE_PATH=\"{}/data/dev.sqlite\"",
        linked.canonicalize().unwrap().display()
    )));
    assert_eq!(fs::read_to_string(&main_env).unwrap(), initial);

    let rotated = "OPENAI_API_KEY=rotated\nAPI_PORT=1\n";
    fs::write(&main_env, rotated).unwrap();
    let edited = format!("{seeded}LOCAL_ONLY=keep\n");
    fs::write(&linked_env, &edited).unwrap();
    run(&linked, provision).success();
    run(&linked, &["env"]).success();
    assert_eq!(fs::read_to_string(&linked_env).unwrap(), edited);

    let reset = &["env", "--reset-from-main"];
    run(&linked, reset)
        .success()
        .stdout(predicate::str::contains("rotated").not());
    let refreshed = fs::read_to_string(&linked_env).unwrap();
    assert!(refreshed.starts_with("OPENAI_API_KEY=rotated\n"));
    assert!(refreshed.lines().any(|line| line == port));
    assert!(!refreshed.contains("LOCAL_ONLY"));
    assert_eq!(fs::read_to_string(&main_env).unwrap(), rotated);

    fs::write(&main_env, "SECRET=\"unterminated\n").unwrap();
    run(&linked, reset)
        .failure()
        .stderr(predicate::str::contains("unterminated multiline"));
    assert_eq!(fs::read_to_string(&linked_env).unwrap(), refreshed);
    fs::remove_file(&main_env).unwrap();
    run(&linked, reset)
        .failure()
        .stderr(predicate::str::contains(
            "main worktree environment file does not exist",
        ));
    assert_eq!(fs::read_to_string(&linked_env).unwrap(), refreshed);
    fs::remove_file(&linked_env).unwrap();
    run(&linked, provision).success();
    assert!(
        fs::read_to_string(&linked_env)
            .unwrap()
            .starts_with("OPENAI_API_KEY=fallback\n")
    );

    run(&main, provision).success();
    run(&main, reset)
        .failure()
        .stderr(predicate::str::contains("requires a linked Git worktree"));
    assert_eq!(
        fs::read_to_string(&main_env).unwrap(),
        "OPENAI_API_KEY=fallback\n"
    );
}

#[test]
fn scoped_readiness_probes_required_ipv6_http_services_only() {
    let listener = match TcpListener::bind("[::1]:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AddrNotAvailable => return,
        Err(error) => panic!("{error}"),
    };
    let port = listener.local_addr().unwrap().port();
    let http = tiny_http::Server::from_listener(listener, None).unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let workspace = temporary.path();
    fs::write(
        workspace.join("chappai.yaml"),
        format!(
            "project:\n  name: demo\nservices:\n  web:\n    port: {port}\n    target_host: '::1'\n    health:\n      type: http\n      path: /health\n  tracing:\n    required_for_startup: false\n"
        ),
    )
    .unwrap();
    let command = || {
        let mut command = cargo_bin_cmd!("chappai");
        command
            .current_dir(workspace)
            .env("CHAPPAI_DATA_DIR", "./data")
            .env("CHAPPAI_CONFIG_DIR", "./config");
        command
    };
    command()
        .args(["workspace", "provision", "--no-caddy"])
        .assert()
        .success();
    let responder = std::thread::spawn(move || {
        let request = http
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .expect("expected an IPv6 HTTP health request");
        assert_eq!(request.url(), "/health");
        request.respond(tiny_http::Response::empty(204)).unwrap();
    });
    command()
        .args(["workspace", "info", "--json", "--health", "--required-only"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"ready\": true"))
        .stdout(predicate::str::contains("\"name\": \"tracing\"").not());
    responder.join().unwrap();
}

#[test]
fn provisions_and_lists_a_workspace() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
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
        format!(
            "project:\n  name: demo\nservices:\n  api:\n    expose: true\n    port: {port}\n    health:\n      type: http\n      path: /health\n"
        ),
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
        .stdout(predicate::str::contains("\"state\":").not())
        .stdout(predicate::str::contains("\"listener_state\":").not())
        .stdout(predicate::str::contains("api.default.demo.localhost:8080"));

    let health_server = std::thread::spawn(move || {
        // The workspace command first makes a TCP-only connection.
        drop(listener.accept().unwrap());
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        assert!(stream.read(&mut request).unwrap() > 0);
        stream
            .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    cargo_bin_cmd!("chappai")
        .args(["--data-dir", data.to_str().unwrap()])
        .args(["--config-dir", config.to_str().unwrap()])
        .args(["workspace", "info", "--json", "--health", "--path"])
        .arg(&workspace)
        .assert()
        .success()
        .stdout(predicate::str::contains("\"state\": \"down\""))
        .stdout(predicate::str::contains("\"listener_state\": \"up\""));
    health_server.join().unwrap();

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
        .stdout(predicate::str::contains(".env.input"))
        .stdout(predicate::str::contains("`chappai env keys`"));

    cargo_bin_cmd!("chappai")
        .args(["env", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Print variable names from the workspace environment source, never values",
        ));

    cargo_bin_cmd!("chappai")
        .args(["workspace", "info", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Show resolved non-secret ports, direct targets",
        ));
}
