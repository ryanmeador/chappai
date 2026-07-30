use crate::model::{PortLayout, Registry};
use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};

#[cfg(test)]
pub static PORT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub fn port_test_guard() -> std::sync::MutexGuard<'static, ()> {
    PORT_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub fn available_test_port_base(offsets: &[u16]) -> u16 {
    for base in 20_000u16..=39_000 {
        let listeners: Vec<_> = offsets
            .iter()
            .map(|offset| {
                TcpListener::bind(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::LOCALHOST),
                    base + offset,
                ))
            })
            .collect::<std::io::Result<_>>()
            .unwrap_or_default();
        if listeners.len() == offsets.len() {
            return base;
        }
    }
    panic!("could not find an available test port block");
}

pub fn next_project_slot(registry: &Registry) -> Option<u16> {
    let layout = &registry.settings.ports;
    let capacity = ((layout.primary_end as u32 - layout.base as u32) / layout.project_stride as u32
        + 1) as u16;
    let occupied: HashSet<_> = registry
        .projects
        .iter()
        .filter_map(|project| project.slot)
        .collect();
    (0..capacity).find(|slot| !occupied.contains(slot))
}

pub fn next_workspace_slot(registry: &Registry, project_id: uuid::Uuid) -> Option<u16> {
    let layout = &registry.settings.ports;
    let capacity = layout.project_stride / layout.worktree_stride;
    let occupied: HashSet<_> = registry
        .workspaces
        .iter()
        .filter(|workspace| workspace.project_id == project_id)
        .filter_map(|workspace| workspace.slot)
        .collect();
    (0..capacity).find(|slot| !occupied.contains(slot))
}

pub fn allocate_workspace_service(
    registry: &Registry,
    project_slot: Option<u16>,
    workspace_slot: Option<u16>,
    allocation_key: &str,
) -> Result<(u16, bool)> {
    let layout = &registry.settings.ports;
    if let (Some(project_slot), Some(workspace_slot)) = (project_slot, workspace_slot) {
        let block_start = layout.base as u32
            + project_slot as u32 * layout.project_stride as u32
            + workspace_slot as u32 * layout.worktree_stride as u32;
        let used: HashSet<_> = registry
            .services
            .iter()
            .map(|service| service.port)
            .collect();
        for offset in 0..layout.worktree_stride as u32 {
            let candidate = block_start + offset;
            if candidate <= layout.primary_end as u32 {
                let candidate = candidate as u16;
                if !used.contains(&candidate) && port_is_available(candidate) {
                    return Ok((candidate, true));
                }
            }
        }
    }
    allocate_fallback(registry, layout, allocation_key).map(|port| (port, false))
}

pub fn allocate_shared_service(registry: &Registry, allocation_key: &str) -> Result<u16> {
    allocate_fallback(registry, &registry.settings.ports, allocation_key)
}

fn allocate_fallback(registry: &Registry, layout: &PortLayout, key: &str) -> Result<u16> {
    let width = layout.fallback_end as u32 - layout.fallback_base as u32 + 1;
    let digest = Sha256::digest(key.as_bytes());
    let offset = u64::from_be_bytes(digest[..8].try_into().unwrap()) % width as u64;
    let used: HashSet<_> = registry
        .services
        .iter()
        .map(|service| service.port)
        .collect();

    for probe in 0..width {
        let candidate = layout.fallback_base as u32 + (offset as u32 + probe) % width;
        let candidate = candidate as u16;
        if !used.contains(&candidate) && port_is_available(candidate) {
            return Ok(candidate);
        }
    }
    bail!("fallback port range is exhausted")
}

fn port_is_available(port: u16) -> bool {
    TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Project, Service, Workspace};
    use chrono::Utc;
    use uuid::Uuid;

    #[test]
    fn allocates_project_and_worktree_blocks() {
        let _guard = port_test_guard();
        let mut registry = Registry::default();
        let base = available_test_port_base(&[0]);
        registry.settings.ports.base = base;
        registry.settings.ports.primary_end = base + 999;
        let now = Utc::now();
        let project_id = Uuid::new_v4();
        registry.projects.push(Project {
            id: project_id,
            key: "one".into(),
            name: "one".into(),
            slot: Some(0),
            created_at: now,
            updated_at: now,
        });
        registry.workspaces.push(Workspace {
            id: Uuid::new_v4(),
            key: "a".into(),
            project_id,
            name: "a".into(),
            path: "/a".into(),
            slot: Some(0),
            git: None,
            created_at: now,
            updated_at: now,
        });

        assert_eq!(next_project_slot(&registry), Some(1));
        assert_eq!(next_workspace_slot(&registry, project_id), Some(1));
        assert_eq!(
            allocate_workspace_service(&registry, Some(0), Some(0), "one/a/web").unwrap(),
            (base, true)
        );
    }

    #[test]
    fn falls_back_when_primary_block_is_full() {
        let _guard = port_test_guard();
        let mut registry = Registry::default();
        let workspace_id = Uuid::new_v4();
        let now = Utc::now();
        for port in 3000..3010 {
            registry.services.push(Service {
                id: Uuid::new_v4(),
                workspace_id: Some(workspace_id),
                name: format!("service-{port}"),
                port,
                target_host: "127.0.0.1".into(),
                primary_port: true,
                aliases: Vec::new(),
                exposure: crate::model::Exposure::None,
                health: None,
                created_at: now,
                updated_at: now,
            });
        }

        let (port, primary) =
            allocate_workspace_service(&registry, Some(0), Some(0), "overflow").unwrap();
        assert!((40000..=59999).contains(&port));
        assert!(!primary);
    }
}
