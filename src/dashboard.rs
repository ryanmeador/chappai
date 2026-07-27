use crate::app::{App, SharedServiceOptions};
use crate::caddy::SyncOptions;
use crate::platform;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::net::TcpListener;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use uuid::Uuid;

const HTML: &str = include_str!("../assets/dashboard.html");
const CSS: &str = include_str!("../assets/dashboard.css");
const JAVASCRIPT: &str = include_str!("../assets/dashboard.js");

#[derive(Clone, Debug)]
pub struct DashboardOptions {
    pub port: Option<u16>,
    pub open: bool,
    pub sync_caddy: bool,
}

pub fn run(app: App, options: DashboardOptions) -> Result<()> {
    if options.port == Some(0) {
        bail!("dashboard port must be greater than zero");
    }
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
            reqwest::Url::parse(header.value.as_str())
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .is_some_and(|host| trusted_hostname(&host))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use std::thread;

    #[test]
    fn dashboard_assets_are_embedded() {
        assert!(HTML.contains("__CHAPPAI_TOKEN__"));
        assert!(CSS.contains(":root"));
        assert!(JAVASCRIPT.contains("/api/status"));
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

        let response = reqwest::blocking::get(format!("http://{address}/"))
            .unwrap()
            .text()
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

        let response = reqwest::blocking::Client::new()
            .post(format!("http://{address}/api/cleanup"))
            .send()
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN);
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

        let response = reqwest::blocking::Client::new()
            .get(format!("http://{address}/"))
            .header("Host", "attacker.example")
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 421);
        handle.join().unwrap();
    }
}
