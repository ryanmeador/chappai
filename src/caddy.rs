use crate::model::{Alias, Registry, Service};
use anyhow::{Context, Result, bail};
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{ETAG, IF_MATCH};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

const ROUTE_ID: &str = "chappai.routes.v1";

#[derive(Clone, Debug, Default)]
pub struct SyncOptions {
    pub admin_url: Option<String>,
    pub server: Option<String>,
    pub public_origin: Option<String>,
    pub allow_remote_admin: bool,
}

#[derive(Clone, Debug)]
pub struct SyncResult {
    pub server: String,
    pub origin_template: String,
    pub route_count: usize,
    pub env_files_updated: usize,
    pub warnings: Vec<String>,
}

pub struct CaddyClient;

#[derive(Clone, Debug, Serialize)]
pub struct CaddyStatus {
    pub reachable: bool,
    pub in_sync: bool,
    pub server: Option<String>,
    pub error: Option<String>,
}

impl CaddyClient {
    pub fn sync(registry: &Registry, options: &SyncOptions) -> Result<SyncResult> {
        let admin_url = options
            .admin_url
            .clone()
            .or_else(|| std::env::var("CADDY_ADMIN").ok())
            .unwrap_or_else(|| registry.settings.caddy.admin_url.clone());
        validate_admin_url(&admin_url, options.allow_remote_admin)?;
        let client = Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .context("create Caddy Admin API client")?;
        let base = admin_url.trim_end_matches('/');

        for _ in 0..4 {
            let response = client
                .get(format!("{base}/config/apps/http"))
                .send()
                .context("connect to Caddy Admin API")?;
            let (http_app, etag) = response_json(response, "read Caddy HTTP configuration")?;
            let servers = servers(&http_app)?;
            let configured_server = options.server.as_deref().or(registry
                .settings
                .caddy
                .server
                .as_deref());
            let server = select_server(servers, configured_server)?;
            let server_config = servers
                .get(&server)
                .context("selected Caddy server disappeared")?;
            let origin_template = options
                .public_origin
                .clone()
                .or_else(|| registry.settings.caddy.public_origin.clone())
                .map(validate_origin_template)
                .transpose()?
                .unwrap_or_else(|| infer_origin(&http_app, server_config).unwrap_or_default());
            if origin_template.is_empty() {
                bail!(
                    "could not infer the public URL for Caddy server {server}; configure caddy.public_origin"
                );
            }

            let route = build_owned_route(&registry.services);
            let route_count = registry
                .services
                .iter()
                .map(|service| service.aliases.len())
                .sum();
            let existing = server_config
                .get("routes")
                .and_then(Value::as_array)
                .is_some_and(|routes| {
                    routes
                        .iter()
                        .any(|route| route.get("@id") == Some(&json!(ROUTE_ID)))
                });

            let request = if existing {
                client.patch(format!("{base}/id/{ROUTE_ID}"))
            } else if server_config
                .get("routes")
                .and_then(Value::as_array)
                .is_some()
            {
                client.put(format!("{base}/config/apps/http/servers/{server}/routes/0"))
            } else {
                client.post(format!("{base}/config/apps/http/servers/{server}/routes"))
            };
            let payload = if !existing
                && server_config
                    .get("routes")
                    .and_then(Value::as_array)
                    .is_none()
            {
                json!([route])
            } else {
                route
            };
            let mut request = request.json(&payload);
            if let Some(etag) = &etag {
                request = request.header(IF_MATCH, etag);
            }
            let response = request.send().context("update Chappai Caddy routes")?;
            if response.status() == StatusCode::PRECONDITION_FAILED {
                continue;
            }
            if !response.status().is_success() {
                let status = response.status();
                let body = response.text().unwrap_or_default();
                bail!("Caddy rejected route update with {status}: {body}");
            }
            return Ok(SyncResult {
                server,
                origin_template,
                route_count,
                env_files_updated: 0,
                warnings: Vec::new(),
            });
        }
        bail!("Caddy configuration changed repeatedly while synchronizing; try again")
    }

    pub fn status(registry: &Registry) -> CaddyStatus {
        match Self::status_inner(registry) {
            Ok(status) => status,
            Err(error) => CaddyStatus {
                reachable: false,
                in_sync: false,
                server: registry.settings.caddy.resolved_server.clone(),
                error: Some(format!("{error:#}")),
            },
        }
    }

    fn status_inner(registry: &Registry) -> Result<CaddyStatus> {
        let admin_url = std::env::var("CADDY_ADMIN")
            .unwrap_or_else(|_| registry.settings.caddy.admin_url.clone());
        validate_admin_url(&admin_url, false)?;
        let client = Client::builder()
            .timeout(Duration::from_secs(1))
            .build()
            .context("create Caddy Admin API client")?;
        let response = client
            .get(format!(
                "{}/config/apps/http",
                admin_url.trim_end_matches('/')
            ))
            .send()
            .context("connect to Caddy Admin API")?;
        let (http_app, _) = response_json(response, "read Caddy HTTP configuration")?;
        let servers = servers(&http_app)?;
        let server_name = select_server(servers, registry.settings.caddy.server.as_deref())?;
        let expected = build_owned_route(&registry.services);
        let actual = servers
            .get(&server_name)
            .and_then(|server| server.get("routes"))
            .and_then(Value::as_array)
            .and_then(|routes| {
                routes
                    .iter()
                    .find(|route| route.get("@id") == Some(&json!(ROUTE_ID)))
            });
        Ok(CaddyStatus {
            reachable: true,
            in_sync: actual == Some(&expected),
            server: Some(server_name),
            error: None,
        })
    }
}

fn response_json(response: Response, action: &str) -> Result<(Value, Option<String>)> {
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().unwrap_or_default();
        bail!("{action} failed with {status}: {body}");
    }
    let etag = response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let value = response.json().with_context(|| action.to_owned())?;
    Ok((value, etag))
}

fn servers(http_app: &Value) -> Result<&Map<String, Value>> {
    http_app
        .get("servers")
        .and_then(Value::as_object)
        .context("Caddy has no configured HTTP servers")
}

fn select_server(servers: &Map<String, Value>, configured: Option<&str>) -> Result<String> {
    if let Some(name) = configured {
        if !servers.contains_key(name) {
            bail!("configured Caddy server {name} does not exist");
        }
        return Ok(name.to_owned());
    }
    let owners: Vec<_> = servers
        .iter()
        .filter(|(_, server)| {
            server
                .get("routes")
                .and_then(Value::as_array)
                .is_some_and(|routes| {
                    routes
                        .iter()
                        .any(|route| route.get("@id") == Some(&json!(ROUTE_ID)))
                })
        })
        .map(|(name, _)| name.clone())
        .collect();
    if owners.len() == 1 {
        return Ok(owners[0].clone());
    }
    if owners.len() > 1 {
        bail!("multiple Caddy servers contain the Chappai route ID");
    }

    let candidates: Vec<_> = servers
        .keys()
        .filter(|name| !name.contains("auto_https_redirect"))
        .cloned()
        .collect();
    match candidates.as_slice() {
        [server] => Ok(server.clone()),
        [] => bail!("Caddy has no suitable HTTP server"),
        _ => bail!(
            "Caddy has multiple HTTP servers ({}); configure caddy.server",
            candidates.join(", ")
        ),
    }
}

fn infer_origin(http_app: &Value, server: &Value) -> Result<String> {
    let http_port = http_app
        .get("http_port")
        .and_then(Value::as_u64)
        .unwrap_or(80) as u16;
    let https_port = http_app
        .get("https_port")
        .and_then(Value::as_u64)
        .unwrap_or(443) as u16;
    let listeners: Vec<_> = server
        .get("listen")
        .and_then(Value::as_array)
        .context("selected Caddy server has no listeners")?
        .iter()
        .filter_map(Value::as_str)
        .map(listener_port)
        .collect::<Result<_>>()?;

    if listeners.contains(&https_port) {
        return Ok(origin("https", https_port));
    }
    if listeners.contains(&http_port) {
        return Ok(origin("http", http_port));
    }
    if listeners.len() != 1 {
        bail!("selected Caddy server has ambiguous listeners");
    }
    let tls = server
        .get("tls_connection_policies")
        .and_then(Value::as_array)
        .is_some_and(|policies| !policies.is_empty());
    Ok(origin(if tls { "https" } else { "http" }, listeners[0]))
}

fn listener_port(listener: &str) -> Result<u16> {
    let port = listener
        .rsplit(':')
        .next()
        .context("Caddy listener has no port")?;
    if port.contains('-') {
        bail!("Caddy listener ranges are not supported for URL inference");
    }
    port.parse()
        .with_context(|| format!("could not parse Caddy listener {listener}"))
}

fn origin(scheme: &str, port: u16) -> String {
    if (scheme == "http" && port == 80) || (scheme == "https" && port == 443) {
        format!("{scheme}://{{host}}")
    } else {
        format!("{scheme}://{{host}}:{port}")
    }
}

fn validate_origin_template(origin: String) -> Result<String> {
    if !origin.contains("{host}") {
        bail!("Caddy public origin must contain {{host}}");
    }
    let parsed = reqwest::Url::parse(&origin.replace("{host}", "localhost"))
        .context("parse Caddy public origin")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("Caddy public origin must use http or https");
    }
    Ok(origin.trim_end_matches('/').to_owned())
}

fn validate_admin_url(admin_url: &str, allow_remote: bool) -> Result<()> {
    let url = reqwest::Url::parse(admin_url).context("parse Caddy Admin API URL")?;
    if url.scheme() != "http" {
        bail!("Caddy Admin API URL must use http");
    }
    let host = url.host_str().context("Caddy Admin API URL has no host")?;
    let local = host == "localhost"
        || host == "::1"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    if !local && !allow_remote {
        bail!("refusing non-loopback Caddy Admin API; use --allow-remote-admin explicitly");
    }
    Ok(())
}

fn build_owned_route(services: &[Service]) -> Value {
    let routes: Vec<_> = services
        .iter()
        .flat_map(|service| {
            service
                .aliases
                .iter()
                .map(move |alias| build_service_route(service, alias))
        })
        .collect();
    json!({
        "@id": ROUTE_ID,
        "handle": [{
            "handler": "subroute",
            "routes": routes
        }]
    })
}

fn build_service_route(service: &Service, alias: &Alias) -> Value {
    let mut matcher = BTreeMap::new();
    matcher.insert("host", json!([alias.hostname]));
    if alias.local_only {
        matcher.insert("remote_ip", json!({"ranges": ["127.0.0.0/8", "::1"]}));
    }
    let dial = if service.target_host.contains(':') && !service.target_host.starts_with('[') {
        format!("[{}]:{}", service.target_host, service.port)
    } else {
        format!("{}:{}", service.target_host, service.port)
    };
    json!({
        "match": [matcher],
        "handle": [{
            "handler": "reverse_proxy",
            "upstreams": [{"dial": dial}]
        }],
        "terminal": true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Exposure, Service};
    use chrono::Utc;
    use uuid::Uuid;

    fn service(local_only: bool) -> Service {
        Service {
            id: Uuid::new_v4(),
            workspace_id: None,
            name: "api".into(),
            port: 3000,
            target_host: "127.0.0.1".into(),
            primary_port: true,
            aliases: vec![Alias {
                hostname: "api.localhost".into(),
                local_only,
            }],
            exposure: Exposure::Local,
            health: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn local_routes_require_a_loopback_client() {
        let route = build_owned_route(&[service(true)]);
        assert_eq!(
            route["handle"][0]["routes"][0]["match"][0]["remote_ip"]["ranges"],
            json!(["127.0.0.0/8", "::1"])
        );
    }

    #[test]
    fn remote_routes_do_not_get_a_loopback_matcher() {
        let route = build_owned_route(&[service(false)]);
        assert!(
            route["handle"][0]["routes"][0]["match"][0]
                .get("remote_ip")
                .is_none()
        );
    }

    #[test]
    fn infers_standard_and_nonstandard_origins() {
        let app = json!({"http_port": 80, "https_port": 443});
        assert_eq!(
            infer_origin(&app, &json!({"listen": [":443"]})).unwrap(),
            "https://{host}"
        );
        assert_eq!(
            infer_origin(&app, &json!({"listen": ["127.0.0.1:8080"]})).unwrap(),
            "http://{host}:8080"
        );
    }

    #[test]
    fn rejects_remote_admin_by_default() {
        assert!(validate_admin_url("http://192.168.1.4:2019", false).is_err());
        assert!(validate_admin_url("http://127.0.0.1:2019", false).is_ok());
    }
}
