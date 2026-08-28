use crate::app::{App, SharedServiceOptions};
use crate::caddy::SyncOptions;
use crate::http::HttpClient;
use crate::platform;
use crate::url_parse::ParsedUrl;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use uuid::Uuid;

const HTML: &str = include_str!("../assets/dashboard.html");
const CSS: &str = include_str!("../assets/dashboard.css");
const JAVASCRIPT: &str = include_str!("../assets/dashboard.js");
const FAVICON: &[u8] = include_bytes!("../assets/favicon.png");

#[derive(Clone, Debug)]
pub struct DashboardOptions {
    pub port: Option<u16>,
    pub open: bool,
    pub sync_caddy: bool,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
struct DashboardInstance {
    pid: u32,
    public_url: String,
    backend_url: String,
}

enum DashboardLock {
    Acquired(File),
    Running(File),
}

pub fn run(app: App, options: DashboardOptions) -> Result<()> {
    if options.port == Some(0) {
        bail!("dashboard port must be greater than zero");
    }
    let mut dashboard_lock = match acquire_dashboard_lock(&app.dashboard_lock_path())? {
        DashboardLock::Acquired(file) => file,
        DashboardLock::Running(mut file) => {
            let instance = wait_for_dashboard_instance(&mut file)?;
            let url = reachable_dashboard_url(&instance);
            println!(
                "dashboard\t{url}\tbackend {}\talready running (pid {})",
                instance.backend_url, instance.pid
            );
            if options.open {
                platform::open_url(&url)?;
            }
            return Ok(());
        }
    };
    let existing = app.shared_service("chappai")?;
    let requested_port = options
        .port
        .or_else(|| existing.as_ref().map(|service| service.port));
    let reserved_listener = requested_port
        .map(|port| {
            TcpListener::bind(("127.0.0.1", port))
                .with_context(|| format!("bind dashboard to 127.0.0.1:{port}"))
        })
        .transpose()?;
    let service = app.add_shared_service(SharedServiceOptions {
        name: "chappai".to_owned(),
        port: options.port,
        target_host: "127.0.0.1".to_owned(),
        aliases: vec!["chappai.localhost".to_owned()],
        remote_aliases: Vec::new(),
        expose: true,
    })?;
    let address = format!("127.0.0.1:{}", service.port);
    let listener = match reserved_listener {
        Some(listener) => listener,
        None => match TcpListener::bind(&address) {
            Ok(listener) => listener,
            Err(error) => {
                let _ = app.remove_shared_service("chappai");
                return Err(error).with_context(|| format!("bind dashboard to {address}"));
            }
        },
    };
    let server = Server::from_listener(listener, None)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let mut public_url = format!("http://{address}");
    if options.sync_caddy {
        match app.caddy_sync(SyncOptions::default()) {
            Ok(result) => {
                public_url = result
                    .origin_template
                    .replace("{host}", "chappai.localhost");
                for warning in result.warnings {
                    eprintln!("warning: {warning}");
                }
            }
            Err(error) => eprintln!("warning: Caddy was not synchronized: {error:#}"),
        }
    }
    publish_dashboard_instance(
        &mut dashboard_lock,
        &DashboardInstance {
            pid: std::process::id(),
            public_url: public_url.clone(),
            backend_url: format!("http://{address}"),
        },
    )?;
    println!("dashboard\t{public_url}\tbackend {address}");
    if options.open {
        platform::open_url(&public_url)?;
    }

    let token = Uuid::new_v4().to_string();
    for request in server.incoming_requests() {
        if let Err(error) = handle_request(&app, request, &token) {
            eprintln!("dashboard request failed: {error:#}");
        }
    }
    Ok(())
}

fn acquire_dashboard_lock(path: &Path) -> Result<DashboardLock> {
    let parent = path.parent().context("dashboard lock path has no parent")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("create data directory {}", parent.display()))?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("open dashboard lock {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {
            file.set_len(0).context("clear dashboard lock metadata")?;
            Ok(DashboardLock::Acquired(file))
        }
        Err(TryLockError::WouldBlock) => Ok(DashboardLock::Running(file)),
        Err(TryLockError::Error(error)) => Err(error).context("lock dashboard process"),
    }
}

fn publish_dashboard_instance(file: &mut File, instance: &DashboardInstance) -> Result<()> {
    file.set_len(0)
        .context("clear dashboard instance metadata")?;
    file.seek(SeekFrom::Start(0))
        .context("seek dashboard instance metadata")?;
    serde_json::to_writer(&mut *file, instance).context("serialize dashboard instance metadata")?;
    file.write_all(b"\n")
        .context("finish dashboard instance metadata")?;
    file.flush().context("flush dashboard instance metadata")
}

fn wait_for_dashboard_instance(file: &mut File) -> Result<DashboardInstance> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        file.seek(SeekFrom::Start(0))
            .context("seek dashboard instance metadata")?;
        let mut contents = String::new();
        file.read_to_string(&mut contents)
            .context("read dashboard instance metadata")?;
        if let Ok(instance) = serde_json::from_str(&contents) {
            return Ok(instance);
        }
        if Instant::now() >= deadline {
            bail!("dashboard is already starting but has not published its address");
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn reachable_dashboard_url(instance: &DashboardInstance) -> String {
    if instance.public_url == instance.backend_url
        || HttpClient::new(Duration::from_millis(500))
            .get_status(&instance.public_url)
            .is_ok_and(|status| (200..400).contains(&status))
    {
        instance.public_url.clone()
    } else {
        instance.backend_url.clone()
    }
}

fn handle_request(app: &App, request: Request, token: &str) -> Result<()> {
    if !trusted_host(&request) {
        return respond(
            request,
            StatusCode(421),
            "application/json",
            "{\"error\":\"untrusted host\"}".to_owned(),
        );
    }
    let path = request.url().split('?').next().unwrap_or(request.url());
    match (request.method(), path) {
        (&Method::Get, "/") => {
            let html = HTML.replace("__CHAPPAI_TOKEN__", token);
            respond(request, StatusCode(200), "text/html; charset=utf-8", html)
        }
        (&Method::Get, "/assets/dashboard.css") => respond(
            request,
            StatusCode(200),
            "text/css; charset=utf-8",
            CSS.to_owned(),
        ),
        (&Method::Get, "/assets/dashboard.js") => respond(
            request,
            StatusCode(200),
            "text/javascript; charset=utf-8",
            JAVASCRIPT.to_owned(),
        ),
        (&Method::Get, "/assets/favicon.png") => {
            respond_bytes(request, StatusCode(200), "image/png", FAVICON)
        }
        (&Method::Get, "/api/status") => {
            let body = serde_json::to_string(&app.status()?)?;
            respond(request, StatusCode(200), "application/json", body)
        }
        (&Method::Post, "/api/cleanup") => {
            if !authorized(&request, token) {
                return respond(
                    request,
                    StatusCode(403),
                    "application/json",
                    "{\"error\":\"forbidden\"}".to_owned(),
                );
            }
            let (workspaces, services) = app.cleanup_stale()?;
            let caddy_error = app
                .caddy_sync(SyncOptions::default())
                .err()
                .map(|error| format!("{error:#}"));
            json_response(
                request,
                &MutationResponse {
                    ok: true,
                    workspaces,
                    services,
                    error: caddy_error,
                },
            )
        }
        (&Method::Post, "/api/caddy/sync") => {
            if !authorized(&request, token) {
                return respond(
                    request,
                    StatusCode(403),
                    "application/json",
                    "{\"error\":\"forbidden\"}".to_owned(),
                );
            }
            match app.caddy_sync(SyncOptions::default()) {
                Ok(result) => json_response(
                    request,
                    &MutationResponse {
                        ok: true,
                        workspaces: 0,
                        services: result.route_count,
                        error: None,
                    },
                ),
                Err(error) => respond(
                    request,
                    StatusCode(502),
                    "application/json",
                    serde_json::to_string(&MutationResponse {
                        ok: false,
                        workspaces: 0,
                        services: 0,
                        error: Some(format!("{error:#}")),
                    })?,
                ),
            }
        }
        _ => respond(
            request,
            StatusCode(404),
            "application/json",
            "{\"error\":\"not found\"}".to_owned(),
        ),
    }
}

#[derive(Serialize)]
struct MutationResponse {
    ok: bool,
    workspaces: usize,
    services: usize,
    error: Option<String>,
}

fn authorized(request: &Request, token: &str) -> bool {
    let token_valid = request
        .headers()
        .iter()
        .any(|header| header.field.equiv("X-Chappai-Token") && header.value.as_str() == token);
    token_valid && trusted_origin(request)
}

fn trusted_host(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Host"))
        .is_some_and(|header| trusted_hostname(header.value.as_str()))
}

fn trusted_origin(request: &Request) -> bool {
    if let Some(site) = request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Sec-Fetch-Site"))
        .map(|header| header.value.as_str())
        && !matches!(site, "same-origin" | "none")
    {
        return false;
    }
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Origin"))
        .is_none_or(|header| {
            ParsedUrl::parse(header.value.as_str())
                .ok()
                .is_some_and(|url| trusted_hostname(&url.host))
        })
}

fn trusted_hostname(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let hostname = if host.starts_with('[') {
        host.split_once(']').map(|(value, _)| format!("{value}]"))
    } else if let Some((name, port)) = host.rsplit_once(':') {
        if port.parse::<u16>().is_ok() {
            Some(name.to_owned())
        } else {
            Some(host)
        }
    } else {
        Some(host)
    };
    matches!(
        hostname.as_deref(),
        Some("chappai.localhost" | "localhost" | "127.0.0.1" | "[::1]")
    )
}

fn json_response(request: Request, body: &impl Serialize) -> Result<()> {
    respond(
        request,
        StatusCode(200),
        "application/json",
        serde_json::to_string(body)?,
    )
}

fn respond(request: Request, status: StatusCode, content_type: &str, body: String) -> Result<()> {
    let content_type = Header::from_bytes("Content-Type", content_type)
        .map_err(|_| anyhow::anyhow!("invalid Content-Type header"))?;
    let security = Header::from_bytes(
        "Content-Security-Policy",
        "default-src 'self'; connect-src 'self'; style-src 'self'",
    )
    .map_err(|_| anyhow::anyhow!("invalid security header"))?;
    request
        .respond(
            Response::from_string(body)
                .with_status_code(status)
                .with_header(content_type)
                .with_header(security),
        )
        .context("send dashboard response")?;
    Ok(())
}

fn respond_bytes(
    request: Request,
    status: StatusCode,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    let content_type = Header::from_bytes("Content-Type", content_type)
        .map_err(|_| anyhow::anyhow!("invalid Content-Type header"))?;
    let security = Header::from_bytes(
        "Content-Security-Policy",
        "default-src 'self'; connect-src 'self'; style-src 'self'",
    )
    .map_err(|_| anyhow::anyhow!("invalid security header"))?;
    request
        .respond(
            Response::from_data(body.to_owned())
                .with_status_code(status)
                .with_header(content_type)
                .with_header(security),
        )
        .context("send dashboard response")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use std::fs;
    use std::thread;

    #[test]
    fn dashboard_assets_are_embedded() {
        assert!(HTML.contains("__CHAPPAI_TOKEN__"));
        assert!(HTML.contains("/assets/favicon.png"));
        assert!(CSS.contains(":root"));
        assert!(JAVASCRIPT.contains("/api/status"));
        assert!(!FAVICON.is_empty());
    }

    #[test]
    fn dashboard_lock_advertises_the_running_instance() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("data/dashboard.lock");
        let mut owner = match acquire_dashboard_lock(&path).unwrap() {
            DashboardLock::Acquired(file) => file,
            DashboardLock::Running(_) => panic!("first dashboard did not acquire the lock"),
        };
        let expected = DashboardInstance {
            pid: 42,
            public_url: "http://chappai.localhost".into(),
            backend_url: "http://127.0.0.1:3999".into(),
        };
        publish_dashboard_instance(&mut owner, &expected).unwrap();

        let mut contender = match acquire_dashboard_lock(&path).unwrap() {
            DashboardLock::Running(file) => file,
            DashboardLock::Acquired(_) => panic!("second dashboard acquired the lock"),
        };
        assert_eq!(
            wait_for_dashboard_instance(&mut contender).unwrap(),
            expected
        );
    }

    #[test]
    fn dashboard_lock_waits_for_startup_metadata() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("data/dashboard.lock");
        let mut owner = match acquire_dashboard_lock(&path).unwrap() {
            DashboardLock::Acquired(file) => file,
            DashboardLock::Running(_) => panic!("first dashboard did not acquire the lock"),
        };
        let mut contender = match acquire_dashboard_lock(&path).unwrap() {
            DashboardLock::Running(file) => file,
            DashboardLock::Acquired(_) => panic!("second dashboard acquired the lock"),
        };
        let expected = DashboardInstance {
            pid: 42,
            public_url: "http://127.0.0.1:3999".into(),
            backend_url: "http://127.0.0.1:3999".into(),
        };
        let waiter = thread::spawn(move || wait_for_dashboard_instance(&mut contender).unwrap());
        thread::sleep(Duration::from_millis(50));
        publish_dashboard_instance(&mut owner, &expected).unwrap();

        assert_eq!(waiter.join().unwrap(), expected);
    }

    #[test]
    fn acquiring_an_unlocked_dashboard_lock_clears_stale_metadata() {
        let temporary = tempfile::tempdir().unwrap();
        let data = temporary.path().join("data");
        fs::create_dir(&data).unwrap();
        let path = data.join("dashboard.lock");
        fs::write(&path, "stale metadata").unwrap();

        let _owner = match acquire_dashboard_lock(&path).unwrap() {
            DashboardLock::Acquired(file) => file,
            DashboardLock::Running(_) => panic!("stale lock was treated as running"),
        };
        assert_eq!(fs::read_to_string(path).unwrap(), "");
    }

    #[test]
    fn a_second_dashboard_invocation_uses_the_running_instance() {
        let temporary = tempfile::tempdir().unwrap();
        let paths = AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        };
        let mut owner = match acquire_dashboard_lock(&paths.dashboard_lock()).unwrap() {
            DashboardLock::Acquired(file) => file,
            DashboardLock::Running(_) => panic!("first dashboard did not acquire the lock"),
        };
        publish_dashboard_instance(
            &mut owner,
            &DashboardInstance {
                pid: 42,
                public_url: "http://127.0.0.1:3999".into(),
                backend_url: "http://127.0.0.1:3999".into(),
            },
        )
        .unwrap();

        run(
            App::new(paths),
            DashboardOptions {
                port: Some(4999),
                open: false,
                sync_caddy: true,
            },
        )
        .unwrap();
    }

    #[test]
    fn serves_the_dashboard_with_a_runtime_token() {
        let temporary = tempfile::tempdir().unwrap();
        let app = App::new(AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        });
        let server = Server::http("127.0.0.1:0").unwrap();
        let address = server.server_addr();
        let handle = thread::spawn(move || {
            let request = server.recv().unwrap();
            handle_request(&app, request, "runtime-token").unwrap();
        });

        let response = ureq::get(format!("http://{address}/"))
            .call()
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();
        assert!(response.contains("content=\"runtime-token\""));
        assert!(!response.contains("__CHAPPAI_TOKEN__"));
        handle.join().unwrap();
    }

    #[test]
    fn rejects_dashboard_mutations_without_the_runtime_token() {
        let temporary = tempfile::tempdir().unwrap();
        let app = App::new(AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        });
        let server = Server::http("127.0.0.1:0").unwrap();
        let address = server.server_addr();
        let handle = thread::spawn(move || {
            let request = server.recv().unwrap();
            handle_request(&app, request, "runtime-token").unwrap();
        });

        let response = ureq::post(format!("http://{address}/api/cleanup")).send_empty();
        assert!(matches!(response, Err(ureq::Error::StatusCode(403))));
        handle.join().unwrap();
    }

    #[test]
    fn rejects_untrusted_hostnames_before_serving_the_token() {
        let temporary = tempfile::tempdir().unwrap();
        let app = App::new(AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        });
        let server = Server::http("127.0.0.1:0").unwrap();
        let address = server.server_addr();
        let handle = thread::spawn(move || {
            let request = server.recv().unwrap();
            handle_request(&app, request, "runtime-token").unwrap();
        });

        let response = ureq::get(format!("http://{address}/"))
            .header("Host", "attacker.example")
            .call();
        assert!(matches!(response, Err(ureq::Error::StatusCode(421))));
        handle.join().unwrap();
    }
}
