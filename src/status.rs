use crate::caddy::{CaddyClient, CaddyStatus};
use crate::git;
use crate::model::{HealthCheck, Registry, Service, Workspace};
use serde::Serialize;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize)]
pub struct StatusReport {
    pub workspaces: Vec<WorkspaceStatus>,
    pub services: Vec<ServiceStatus>,
    pub caddy: CaddyStatus,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkspaceStatus {
    pub id: Uuid,
    pub project: String,
    pub name: String,
    pub path: String,
    pub stale: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ServiceStatus {
    pub id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub name: String,
    pub target: String,
    pub url: String,
    pub state: ServiceState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceState {
    Up,
    Down,
    Unknown,
}

pub fn inspect(registry: &Registry) -> StatusReport {
    let workspaces = registry
        .workspaces
        .iter()
        .map(|workspace| {
            let project = registry
                .projects
                .iter()
                .find(|project| project.id == workspace.project_id)
                .map(|project| project.name.clone())
                .unwrap_or_else(|| "unknown".to_owned());
            WorkspaceStatus {
                id: workspace.id,
                project,
                name: workspace.name.clone(),
                path: workspace.path.clone(),
                stale: workspace_is_stale(workspace),
            }
        })
        .collect();
    let services = registry
        .services
        .iter()
        .map(|service| ServiceStatus {
            id: service.id,
            workspace_id: service.workspace_id,
            name: service.name.clone(),
            target: format!("{}:{}", service.target_host, service.port),
            url: service_url(registry, service),
            state: health(service),
        })
        .collect();
    StatusReport {
        workspaces,
        services,
        caddy: CaddyClient::status(registry),
    }
}

pub fn workspace_is_stale(workspace: &Workspace) -> bool {
    let path = Path::new(&workspace.path);
    if !path.is_dir() {
        return true;
    }
    let Some(expected) = &workspace.git else {
        return false;
    };
    git::discover(path).is_none_or(|actual| actual.metadata.common_dir != expected.common_dir)
}

pub fn service_url(registry: &Registry, service: &Service) -> String {
    if let Some(alias) = service.aliases.first() {
        registry
            .settings
            .caddy
            .public_origin
            .as_deref()
            .or(registry.settings.caddy.resolved_origin.as_deref())
            .unwrap_or("http://{host}")
            .replace("{host}", &alias.hostname)
    } else {
        format!("http://{}:{}", service.target_host, service.port)
    }
}

fn health(service: &Service) -> ServiceState {
    match &service.health {
        Some(HealthCheck::Http { path }) => {
            let path = if path.starts_with('/') {
                path.clone()
            } else {
                format!("/{path}")
            };
            let url = format!("http://{}:{}{path}", service.target_host, service.port);
            let result = reqwest::blocking::Client::builder()
                .timeout(Duration::from_millis(700))
                .build()
                .and_then(|client| client.get(url).send());
            match result {
                Ok(response)
                    if response.status().is_success() || response.status().is_redirection() =>
                {
                    ServiceState::Up
                }
                _ => ServiceState::Down,
            }
        }
        Some(HealthCheck::Tcp) | None => tcp_health(service),
    }
}

fn tcp_health(service: &Service) -> ServiceState {
    let addresses: Vec<SocketAddr> =
        match (service.target_host.as_str(), service.port).to_socket_addrs() {
            Ok(addresses) => addresses.collect(),
            Err(_) => return ServiceState::Unknown,
        };
    if addresses
        .iter()
        .any(|address| TcpStream::connect_timeout(address, Duration::from_millis(300)).is_ok())
    {
        ServiceState::Up
    } else {
        ServiceState::Down
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Exposure, Registry, Service};
    use chrono::Utc;
    use std::net::TcpListener;

    #[test]
    fn detects_a_listening_service() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service = Service {
            id: Uuid::new_v4(),
            workspace_id: None,
            name: "test".into(),
            port: listener.local_addr().unwrap().port(),
            target_host: "127.0.0.1".into(),
            primary_port: false,
            aliases: Vec::new(),
            exposure: Exposure::None,
            health: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        assert_eq!(health(&service), ServiceState::Up);
    }

    #[test]
    fn uses_resolved_caddy_origin_for_urls() {
        let mut registry = Registry::default();
        registry.settings.caddy.resolved_origin = Some("https://{host}:8443".into());
        let mut service = service_for_url();
        service.aliases.push(crate::model::Alias {
            hostname: "api.localhost".into(),
            local_only: true,
        });
        assert_eq!(
            service_url(&registry, &service),
            "https://api.localhost:8443"
        );
    }

    fn service_for_url() -> Service {
        Service {
            id: Uuid::new_v4(),
            workspace_id: None,
            name: "api".into(),
            port: 3000,
            target_host: "127.0.0.1".into(),
            primary_port: true,
            aliases: Vec::new(),
            exposure: Exposure::None,
            health: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }
}
