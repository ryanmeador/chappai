use crate::caddy::{CaddyClient, SyncOptions, SyncResult};
use crate::config::{GlobalConfig, ProjectConfig};
use crate::env_file;
use crate::git;
use crate::model::{Alias, Exposure, Project, Registry, Service, Workspace};
use crate::paths::AppPaths;
use crate::ports::{
    allocate_shared_service, allocate_workspace_service, next_project_slot, next_workspace_slot,
};
use crate::registry::RegistryStore;
use crate::status::{self, StatusReport};
use crate::url_parse::ParsedUrl;
use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct App {
    paths: AppPaths,
    store: RegistryStore,
}

#[derive(Clone, Debug)]
pub struct ProvisionOptions {
    pub path: PathBuf,
    pub project_name: Option<String>,
    pub workspace_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ProvisionResult {
    pub project: Project,
    pub workspace: Workspace,
    pub services: Vec<Service>,
    pub env_path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct SharedServiceOptions {
    pub name: String,
    pub port: Option<u16>,
    pub target_host: String,
    pub aliases: Vec<String>,
    pub remote_aliases: Vec<String>,
    pub expose: bool,
}

#[derive(Clone, Debug)]
pub struct StartCommand {
    root: PathBuf,
    command: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkspaceInfo {
    pub project: String,
    pub workspace: String,
    pub path: String,
    pub services: Vec<WorkspaceServiceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceProbe {
    Metadata,
    Health,
    RequiredHealth,
    Listeners,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkspaceServiceInfo {
    pub name: String,
    pub port: u16,
    pub target_host: String,
    pub target: String,
    pub host: Option<String>,
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<status::ServiceState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listener_state: Option<status::ServiceState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_for_startup: Option<bool>,
}

impl StartCommand {
    pub fn exec(self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;

            let error = Command::new("/bin/sh")
                .args(["-c", &self.command])
                .current_dir(&self.root)
                .exec();
            Err(error).context("execute commands.start")
        }
        #[cfg(not(unix))]
        let status = Command::new("/bin/sh")
            .args(["-c", &self.command])
            .current_dir(&self.root)
            .status()
            .context("run commands.start")?;
        #[cfg(not(unix))]
        if !status.success() {
            bail!("commands.start exited with {status}");
        }
        #[cfg(not(unix))]
        Ok(())
    }
}

impl App {
    pub fn new(paths: AppPaths) -> Self {
        let store = RegistryStore::new(paths.clone());
        Self { paths, store }
    }

    pub(crate) fn dashboard_lock_path(&self) -> PathBuf {
        self.paths.dashboard_lock()
    }

    pub fn provision(&self, options: ProvisionOptions) -> Result<ProvisionResult> {
        let requested_path = std::fs::canonicalize(&options.path)
            .with_context(|| format!("resolve workspace path {}", options.path.display()))?;
        let git_context = git::discover(&requested_path);
        let root = git_context
            .as_ref()
            .map(|context| context.root.clone())
            .unwrap_or(requested_path);
        let config_path = root.join("chappai.yaml");
        let config = ProjectConfig::load(&config_path)?;
        let has_explicit_project = options.project_name.is_some() || config.project.name.is_some();
        let project_name = slug(
            options
                .project_name
                .clone()
                .or_else(|| config.project.name.clone())
                .or_else(|| {
                    root.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                })
                .as_deref()
                .context("could not determine project name")?,
        )?;
        let workspace_name = slug(
            options
                .workspace_name
                .or_else(|| config.workspace.name.clone())
                .or_else(|| {
                    git_context
                        .as_ref()
                        .and_then(|context| context.branch.clone())
                })
                .unwrap_or_else(|| "default".to_owned())
                .as_str(),
        )?;
        let candidate_project_key = git_context
            .as_ref()
            .and_then(|context| context.metadata.remote_url.clone())
            .and_then(|remote| git::canonical_remote(&remote))
            .map(|remote| format!("git:{remote}"))
            .or_else(|| {
                git_context
                    .as_ref()
                    .map(|context| format!("git-dir:{}", context.metadata.common_dir))
            })
            .unwrap_or_else(|| {
                if has_explicit_project {
                    format!("configured:{project_name}")
                } else {
                    format!("path:{}", root.display())
                }
            });
        let workspace_key = format!("path:{}", root.display());
        let global_config = GlobalConfig::load(&self.paths.global_config())?;

        let (project, workspace, services, origin_template) = self.store.update(|registry| {
            global_config.apply_to(&mut registry.settings)?;
            migrate_project_keys(registry);
            let project_key = resolve_project_key(
                registry,
                &workspace_key,
                git_context
                    .as_ref()
                    .map(|context| &context.metadata.common_dir),
                &candidate_project_key,
            );
            let project =
                upsert_project(registry, &project_key, &project_name, has_explicit_project);
            let workspace = upsert_workspace(
                registry,
                &workspace_key,
                &workspace_name,
                &root,
                &project,
                git_context.as_ref().map(|context| context.metadata.clone()),
            )?;
            let services = upsert_workspace_services(registry, &config, &project, &workspace)?;
            validate_aliases(registry)?;
            let origin = registry
                .settings
                .caddy
                .public_origin
                .clone()
                .or_else(|| registry.settings.caddy.resolved_origin.clone());
            env_file::validate(
                &root,
                &config,
                &project,
                &workspace,
                &services,
                origin.as_deref(),
            )?;
            Ok((project, workspace, services, origin))
        })?;

        let env_path = env_file::write(
            &root,
            &config,
            &project,
            &workspace,
            &services,
            origin_template.as_deref(),
            env_file::SourceMode::Preserve,
        )?;
        Ok(ProvisionResult {
            project,
            workspace,
            services,
            env_path,
        })
    }

    pub fn regenerate_env(&self, path: &Path, mode: env_file::SourceMode) -> Result<PathBuf> {
        let root = existing_workspace_root(path)?;
        let registry = self.store.read()?;
        let workspace = registry
            .workspaces
            .iter()
            .find(|workspace| workspace.path == root.to_string_lossy())
            .context("workspace is not registered")?;
        let project = registry
            .projects
            .iter()
            .find(|project| project.id == workspace.project_id)
            .context("workspace project is missing from registry")?;
        let services: Vec<_> = registry
            .services
            .iter()
            .filter(|service| service.workspace_id == Some(workspace.id))
            .cloned()
            .collect();
        let config = ProjectConfig::load(&root.join("chappai.yaml"))?;
        let origin = registry.settings.caddy.public_origin.as_deref().or(registry
            .settings
            .caddy
            .resolved_origin
            .as_deref());
        env_file::write(&root, &config, project, workspace, &services, origin, mode)
    }

    pub fn environment_keys(&self, path: &Path) -> Result<BTreeSet<String>> {
        env_file::keys(&existing_workspace_root(path)?)
    }

    pub fn workspace_info(&self, path: &Path) -> Result<WorkspaceInfo> {
        self.inspect_workspace(path, WorkspaceProbe::Metadata)
    }

    pub fn workspace_info_with_health(&self, path: &Path) -> Result<WorkspaceInfo> {
        self.inspect_workspace(path, WorkspaceProbe::Health)
    }

    pub fn inspect_workspace(&self, path: &Path, probe: WorkspaceProbe) -> Result<WorkspaceInfo> {
        let root = workspace_lookup_path(path)?;
        let registry = self.store.read()?;
        let workspace = registry
            .workspaces
            .iter()
            .find(|workspace| workspace.path == root.to_string_lossy())
            .context("workspace is not registered")?;
        let project = registry
            .projects
            .iter()
            .find(|project| project.id == workspace.project_id)
            .context("workspace project is missing from registry")?;
        // Use the current config so an optionality change does not require reprovisioning,
        // and a newly declared required service cannot be mistaken for ready.
        let check_health = matches!(
            probe,
            WorkspaceProbe::Health | WorkspaceProbe::RequiredHealth
        );
        let required = check_health
            .then(|| {
                let config = ProjectConfig::load(&root.join("chappai.yaml"))?;
                config
                    .services
                    .iter()
                    .filter(|(_, service)| service.required_for_startup)
                    .map(|(name, _)| slug(name))
                    .collect::<Result<std::collections::BTreeSet<_>>>()
            })
            .and_then(Result::ok);
        let services: Vec<_> = registry
            .services
            .iter()
            .filter(|service| service.workspace_id == Some(workspace.id))
            .filter(|service| {
                probe != WorkspaceProbe::RequiredHealth
                    || required
                        .as_ref()
                        .is_some_and(|names| names.contains(&service.name))
            })
            .map(|service| {
                let listener_state =
                    (probe != WorkspaceProbe::Metadata).then(|| status::listener_state(service));
                let url = status::service_url(&registry, service);
                let host = url.as_deref().and_then(|url| {
                    ParsedUrl::parse(url)
                        .ok()
                        .map(|url| url.canonical_authority())
                });
                WorkspaceServiceInfo {
                    name: service.name.clone(),
                    port: service.port,
                    target_host: service.target_host.clone(),
                    target: format!("{}:{}", service.target_host, service.port),
                    host,
                    url,
                    state: check_health.then(|| match service.health {
                        Some(crate::model::HealthCheck::Http { .. }) => status::health(service),
                        _ => listener_state.unwrap_or(status::ServiceState::Unknown),
                    }),
                    listener_state,
                    required_for_startup: required
                        .as_ref()
                        .map(|names| names.contains(&service.name)),
                }
            })
            .collect();
        Ok(WorkspaceInfo {
            project: project.name.clone(),
            workspace: workspace.name.clone(),
            path: workspace.path.clone(),
            ready: check_health.then(|| {
                required.is_some_and(|names| {
                    names.iter().all(|name| {
                        services.iter().any(|service| {
                            &service.name == name
                                && service.state == Some(status::ServiceState::Up)
                                && service.listener_state == Some(status::ServiceState::Up)
                        })
                    })
                })
            }),
            services,
        })
    }

    pub fn release_workspace(&self, path: &Path) -> Result<usize> {
        let root = workspace_lookup_path(path)?;
        self.store.update(|registry| {
            let workspace = registry
                .workspaces
                .iter()
                .find(|workspace| workspace.path == root.to_string_lossy())
                .cloned()
                .context("workspace is not registered")?;
            let before = registry.services.len();
            registry
                .services
                .retain(|service| service.workspace_id != Some(workspace.id));
            registry.workspaces.retain(|item| item.id != workspace.id);
            Ok(before - registry.services.len())
        })
    }

    pub fn add_shared_service(&self, options: SharedServiceOptions) -> Result<Service> {
        let name = slug(&options.name)?;
        let global_config = GlobalConfig::load(&self.paths.global_config())?;
        self.store.update(|registry| {
            global_config.apply_to(&mut registry.settings)?;
            let now = Utc::now();
            if let Some(index) = registry
                .services
                .iter()
                .position(|service| service.workspace_id.is_none() && service.name == name)
            {
                let current_port = registry.services[index].port;
                let port = options.port.unwrap_or(current_port);
                ensure_port_unclaimed(registry, port, Some(registry.services[index].id))?;
                let service = &mut registry.services[index];
                service.port = port;
                service.target_host = options.target_host.clone();
                service.aliases = shared_aliases(&name, &options);
                service.exposure = if options.expose {
                    Exposure::Local
                } else {
                    Exposure::None
                };
                service.updated_at = now;
                let result = service.clone();
                validate_aliases(registry)?;
                return Ok(result);
            }

            let port = if let Some(port) = options.port {
                ensure_port_unclaimed(registry, port, None)?;
                port
            } else {
                allocate_shared_service(registry, &format!("shared:{name}"))?
            };
            let service = Service {
                id: Uuid::new_v4(),
                workspace_id: None,
                name: name.clone(),
                port,
                target_host: options.target_host.clone(),
                primary_port: false,
                aliases: shared_aliases(&name, &options),
                exposure: if options.expose {
                    Exposure::Local
                } else {
                    Exposure::None
                },
                health: None,
                created_at: now,
                updated_at: now,
            };
            registry.services.push(service.clone());
            validate_aliases(registry)?;
            Ok(service)
        })
    }

    pub fn remove_shared_service(&self, name: &str) -> Result<()> {
        let name = slug(name)?;
        self.store.update(|registry| {
            let before = registry.services.len();
            registry
                .services
                .retain(|service| !(service.workspace_id.is_none() && service.name == name));
            if before == registry.services.len() {
                bail!("shared service {name} is not registered");
            }
            Ok(())
        })
    }

    pub fn shared_service(&self, name: &str) -> Result<Option<Service>> {
        let name = slug(name)?;
        Ok(self
            .store
            .read()?
            .services
            .into_iter()
            .find(|service| service.workspace_id.is_none() && service.name == name))
    }

    pub fn list_text(&self) -> Result<String> {
        let registry = self.store.read()?;
        let mut output = String::new();
        for service in registry
            .services
            .iter()
            .filter(|service| service.workspace_id.is_none())
        {
            output.push_str(&format!("shared\t{}\t{}\n", service.name, service.port));
        }
        for project in &registry.projects {
            for workspace in registry
                .workspaces
                .iter()
                .filter(|workspace| workspace.project_id == project.id)
            {
                for service in registry
                    .services
                    .iter()
                    .filter(|service| service.workspace_id == Some(workspace.id))
                {
                    output.push_str(&format!(
                        "{}.{}\t{}\t{}\n",
                        workspace.name, project.name, service.name, service.port
                    ));
                }
            }
        }
        Ok(output)
    }

    pub fn status(&self) -> Result<StatusReport> {
        Ok(status::inspect(&self.store.read()?))
    }

    pub fn stale_workspaces(&self) -> Result<Vec<Workspace>> {
        Ok(self
            .store
            .read()?
            .workspaces
            .into_iter()
            .filter(status::workspace_is_stale)
            .collect())
    }

    pub fn cleanup_stale(&self) -> Result<(usize, usize)> {
        self.store.update(|registry| {
            let stale: HashSet<_> = registry
                .workspaces
                .iter()
                .filter(|workspace| status::workspace_is_stale(workspace))
                .map(|workspace| workspace.id)
                .collect();
            let workspace_count = stale.len();
            let before = registry.services.len();
            registry.services.retain(|service| {
                service
                    .workspace_id
                    .is_none_or(|workspace| !stale.contains(&workspace))
            });
            registry
                .workspaces
                .retain(|workspace| !stale.contains(&workspace.id));
            Ok((workspace_count, before - registry.services.len()))
        })
    }

    pub fn service_url(&self, selector: &str) -> Result<String> {
        let registry = self.store.read()?;
        let selector = selector.to_ascii_lowercase();
        let mut matches = Vec::new();
        for service in &registry.services {
            let qualified = service.workspace_id.and_then(|workspace_id| {
                let workspace = registry
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == workspace_id)?;
                let project = registry
                    .projects
                    .iter()
                    .find(|project| project.id == workspace.project_id)?;
                Some(format!(
                    "{}.{}.{}",
                    service.name, workspace.name, project.name
                ))
            });
            if service.name == selector || qualified.as_deref() == Some(selector.as_str()) {
                matches.push(service);
            }
        }
        match matches.as_slice() {
            [service] => {
                status::service_url(&registry, service).context("service has no route to open")
            }
            [] => bail!("service {selector} is not registered"),
            _ => bail!("service selector {selector} is ambiguous; use service.workspace.project"),
        }
    }

    pub fn prepare_start_command(&self, path: &Path) -> Result<StartCommand> {
        let (root, command) = start_command(path)?;
        Ok(StartCommand { root, command })
    }

    pub fn caddy_origin(&self) -> Result<Option<String>> {
        let registry = self.store.read()?;
        Ok(registry
            .settings
            .caddy
            .public_origin
            .or(registry.settings.caddy.resolved_origin))
    }

    pub fn caddy_sync(&self, options: SyncOptions) -> Result<SyncResult> {
        let _caddy_lock = self.lock_caddy()?;
        let global_config = GlobalConfig::load(&self.paths.global_config())?;
        let mut synchronized = None;
        for _ in 0..4 {
            let registry = self.store.update(|registry| {
                global_config.apply_to(&mut registry.settings)?;
                Ok(registry.clone())
            })?;
            let fingerprint = routing_fingerprint(&registry)?;
            let result = CaddyClient::sync(&registry, &options)?;
            let stable_registry = self.store.update(|registry| {
                if routing_fingerprint(registry)? != fingerprint {
                    return Ok(None);
                }
                registry.settings.caddy.resolved_server = Some(result.server.clone());
                registry.settings.caddy.resolved_origin = Some(result.origin_template.clone());
                Ok(Some(registry.clone()))
            })?;
            if let Some(registry) = stable_registry {
                synchronized = Some((result, registry));
                break;
            }
        }
        let (mut result, registry) = synchronized
            .context("registry changed repeatedly while synchronizing Caddy; try again")?;
        for workspace in &registry.workspaces {
            let root = Path::new(&workspace.path);
            let config_path = root.join("chappai.yaml");
            if !root.exists() || !config_path.exists() {
                continue;
            }
            let update = (|| {
                let config = ProjectConfig::load(&config_path)?;
                let project = registry
                    .projects
                    .iter()
                    .find(|project| project.id == workspace.project_id)
                    .context("workspace project is missing from registry")?;
                let services: Vec<_> = registry
                    .services
                    .iter()
                    .filter(|service| service.workspace_id == Some(workspace.id))
                    .cloned()
                    .collect();
                env_file::write(
                    root,
                    &config,
                    project,
                    workspace,
                    &services,
                    Some(&result.origin_template),
                    env_file::SourceMode::Preserve,
                )?;
                Result::<()>::Ok(())
            })();
            match update {
                Ok(()) => result.env_files_updated += 1,
                Err(error) => result.warnings.push(format!(
                    "could not refresh environment for {}: {error:#}",
                    workspace.path
                )),
            }
        }
        Ok(result)
    }

    fn lock_caddy(&self) -> Result<File> {
        std::fs::create_dir_all(&self.paths.data_dir)
            .with_context(|| format!("create data directory {}", self.paths.data_dir.display()))?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.paths.caddy_lock())
            .context("open Caddy synchronization lock")?;
        file.lock().context("lock Caddy synchronization")?;
        Ok(file)
    }
}

fn start_command(path: &Path) -> Result<(PathBuf, String)> {
    let canonical = std::fs::canonicalize(path)
        .with_context(|| format!("resolve workspace path {}", path.display()))?;
    let root = git::discover(&canonical)
        .map(|context| context.root)
        .unwrap_or(canonical);
    let config = ProjectConfig::load(&root.join("chappai.yaml"))?;
    let command = config
        .commands
        .start
        .filter(|command| !command.trim().is_empty())
        .context("commands.start is required by chappai up")?;
    Ok((root, command))
}

fn routing_fingerprint(registry: &Registry) -> Result<Vec<u8>> {
    let routing_state = (
        registry.settings.caddy.server.as_ref(),
        registry.settings.caddy.public_origin.as_ref(),
        &registry.services,
    );
    Ok(Sha256::digest(serde_json::to_vec(&routing_state)?).to_vec())
}

fn workspace_lookup_path(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        return existing_workspace_root(path);
    }
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn existing_workspace_root(path: &Path) -> Result<PathBuf> {
    let canonical = std::fs::canonicalize(path)
        .with_context(|| format!("resolve workspace path {}", path.display()))?;
    Ok(git::discover(&canonical)
        .map(|context| context.root)
        .unwrap_or(canonical))
}

fn upsert_project(registry: &mut Registry, key: &str, name: &str, update_name: bool) -> Project {
    let now = Utc::now();
    if let Some(project) = registry
        .projects
        .iter_mut()
        .find(|project| project.key == key)
    {
        if update_name && project.name != name {
            project.name = name.to_owned();
            project.updated_at = now;
        }
        return project.clone();
    }
    let project = Project {
        id: Uuid::new_v4(),
        key: key.to_owned(),
        name: name.to_owned(),
        slot: next_project_slot(registry),
        created_at: now,
        updated_at: now,
    };
    registry.projects.push(project.clone());
    project
}

fn resolve_project_key(
    registry: &Registry,
    workspace_key: &str,
    git_common_dir: Option<&String>,
    candidate: &str,
) -> String {
    if let Some(project) = registry
        .workspaces
        .iter()
        .find(|workspace| workspace.key == workspace_key)
        .and_then(|workspace| {
            registry
                .projects
                .iter()
                .find(|project| project.id == workspace.project_id)
        })
    {
        return project.key.clone();
    }
    if let Some(common_dir) = git_common_dir
        && let Some(project) = registry
            .workspaces
            .iter()
            .find(|workspace| {
                workspace
                    .git
                    .as_ref()
                    .is_some_and(|git| &git.common_dir == common_dir)
            })
            .and_then(|workspace| {
                registry
                    .projects
                    .iter()
                    .find(|project| project.id == workspace.project_id)
            })
    {
        return project.key.clone();
    }
    candidate.to_owned()
}

fn migrate_project_keys(registry: &mut Registry) {
    let mut index = 0;
    while index < registry.projects.len() {
        let Some(remote) = registry.projects[index].key.strip_prefix("git:") else {
            index += 1;
            continue;
        };
        let canonical = git::canonical_remote(remote)
            .map(|remote| format!("git:{remote}"))
            .unwrap_or_else(|| format!("git:{}", git::sanitize_remote(remote)));
        if canonical == registry.projects[index].key {
            index += 1;
            continue;
        }
        if let Some(target) = registry
            .projects
            .iter()
            .find(|project| project.key == canonical)
            .map(|project| project.id)
        {
            let source = registry.projects[index].id;
            for workspace in &mut registry.workspaces {
                if workspace.project_id == source {
                    workspace.project_id = target;
                }
            }
            registry.projects.remove(index);
        } else {
            registry.projects[index].key = canonical;
            index += 1;
        }
    }
}

fn upsert_workspace(
    registry: &mut Registry,
    key: &str,
    name: &str,
    root: &Path,
    project: &Project,
    git: Option<crate::model::GitMetadata>,
) -> Result<Workspace> {
    let now = Utc::now();
    if let Some(workspace) = registry
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.key == key)
    {
        if workspace.project_id != project.id {
            bail!("workspace is already registered to a different project");
        }
        workspace.name = name.to_owned();
        workspace.git = git;
        workspace.updated_at = now;
        return Ok(workspace.clone());
    }
    let workspace = Workspace {
        id: Uuid::new_v4(),
        key: key.to_owned(),
        project_id: project.id,
        name: name.to_owned(),
        path: root.to_string_lossy().into_owned(),
        slot: next_workspace_slot(registry, project.id),
        git,
        created_at: now,
        updated_at: now,
    };
    registry.workspaces.push(workspace.clone());
    Ok(workspace)
}

fn upsert_workspace_services(
    registry: &mut Registry,
    config: &ProjectConfig,
    project: &Project,
    workspace: &Workspace,
) -> Result<Vec<Service>> {
    let declared: HashSet<_> = config
        .services
        .keys()
        .map(|name| slug(name))
        .collect::<Result<_>>()?;
    registry.services.retain(|service| {
        service.workspace_id != Some(workspace.id) || declared.contains(&service.name)
    });
    let mut services = Vec::new();
    for (configured_name, service_config) in &config.services {
        let name = slug(configured_name)?;
        let now = Utc::now();
        let alias = service_config
            .hostname
            .clone()
            .unwrap_or_else(|| format!("{name}.{}.{}.localhost", workspace.name, project.name));
        let mut aliases = if service_config.expose {
            vec![Alias {
                hostname: normalize_hostname(&alias),
                local_only: true,
            }]
        } else {
            Vec::new()
        };
        aliases.extend(service_config.remote_aliases.iter().map(|hostname| Alias {
            hostname: normalize_hostname(hostname),
            local_only: false,
        }));

        if let Some(index) = registry
            .services
            .iter()
            .position(|service| service.workspace_id == Some(workspace.id) && service.name == name)
        {
            let current_port = registry.services[index].port;
            let port = service_config.port.unwrap_or(current_port);
            ensure_port_unclaimed(registry, port, Some(registry.services[index].id))?;
            let service = &mut registry.services[index];
            service.port = port;
            if service_config.port.is_some() {
                service.primary_port = false;
            }
            service.target_host = service_config.target_host.clone();
            service.aliases = aliases;
            service.exposure = exposure(service_config.expose, &service_config.remote_aliases);
            service.health = service_config.health.clone();
            service.updated_at = now;
            services.push(service.clone());
            continue;
        }

        let (port, primary_port) = if let Some(port) = service_config.port {
            ensure_port_unclaimed(registry, port, None)?;
            (port, false)
        } else {
            allocate_workspace_service(
                registry,
                project.slot,
                workspace.slot,
                &format!("{}/{}/{}", project.key, workspace.key, name),
            )?
        };
        let service = Service {
            id: Uuid::new_v4(),
            workspace_id: Some(workspace.id),
            name,
            port,
            target_host: service_config.target_host.clone(),
            primary_port,
            aliases,
            exposure: exposure(service_config.expose, &service_config.remote_aliases),
            health: service_config.health.clone(),
            created_at: now,
            updated_at: now,
        };
        registry.services.push(service.clone());
        services.push(service);
    }
    Ok(services)
}

fn exposure(local: bool, remote_aliases: &[String]) -> Exposure {
    if !remote_aliases.is_empty() {
        Exposure::Remote
    } else if local {
        Exposure::Local
    } else {
        Exposure::None
    }
}

fn shared_aliases(name: &str, options: &SharedServiceOptions) -> Vec<Alias> {
    let mut aliases: Vec<_> = if options.expose {
        if options.aliases.is_empty() {
            vec![Alias {
                hostname: format!("{name}.localhost"),
                local_only: true,
            }]
        } else {
            options
                .aliases
                .iter()
                .map(|hostname| Alias {
                    hostname: normalize_hostname(hostname),
                    local_only: true,
                })
                .collect()
        }
    } else {
        Vec::new()
    };
    aliases.extend(options.remote_aliases.iter().map(|hostname| Alias {
        hostname: normalize_hostname(hostname),
        local_only: false,
    }));
    aliases
}

fn ensure_port_unclaimed(registry: &Registry, port: u16, except: Option<Uuid>) -> Result<()> {
    if port == 0 {
        bail!("port must be greater than zero");
    }
    if let Some(service) = registry
        .services
        .iter()
        .find(|service| service.port == port && Some(service.id) != except)
    {
        bail!(
            "port {port} is already assigned to service {}",
            service.name
        );
    }
    Ok(())
}

fn validate_aliases(registry: &Registry) -> Result<()> {
    let mut aliases = HashSet::new();
    for service in &registry.services {
        for alias in &service.aliases {
            if !aliases.insert(alias.hostname.clone()) {
                bail!("hostname {} is assigned more than once", alias.hostname);
            }
        }
    }
    Ok(())
}

fn normalize_hostname(value: &str) -> String {
    value
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn slug(value: &str) -> Result<String> {
    let mut slug = String::new();
    let mut separator = false;
    for character in value.to_ascii_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            separator = false;
        } else if !separator && !slug.is_empty() {
            slug.push('-');
            separator = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        bail!("name {value:?} does not contain any hostname-safe characters");
    }
    Ok(slug)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn app(temporary: &tempfile::TempDir) -> App {
        App::new(AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        })
    }

    fn app_with_port_base(temporary: &tempfile::TempDir, base: u16) -> App {
        let config_dir = temporary.path().join("config");
        fs::create_dir_all(&config_dir).unwrap();
        fs::write(
            config_dir.join("config.yaml"),
            format!("ports:\n  base: {base}\n  primary_end: {}\n", base + 999),
        )
        .unwrap();
        app(temporary)
    }

    #[test]
    fn provisions_a_non_git_workspace_and_renders_cross_service_env() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let base = crate::ports::available_test_port_base(&[0, 1, 2]);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            r#"project:
  name: myapp
workspace:
  name: fix-auth
services:
  api:
    expose: true
  web:
    expose: true
  worker: {}
environment:
  values:
    API_ORIGIN: http://${services.api.host}
    WORKER_BIND: ${services.worker.target_host}
    WORKER_TARGET: ${services.worker.target}
"#,
        )
        .unwrap();
        fs::write(
            workspace.join(".env.input"),
            "# local settings\nSECRET=keep\nAPI_ORIGIN=http://old\n",
        )
        .unwrap();

        let result = app_with_port_base(&temporary, base)
            .provision(ProvisionOptions {
                path: workspace.clone(),
                project_name: None,
                workspace_name: None,
            })
            .unwrap();

        assert_eq!(result.services[0].port, base);
        assert_eq!(result.services[1].port, base + 1);
        assert_eq!(
            result.services[0].aliases[0].hostname,
            "api.fix-auth.myapp.localhost"
        );
        let contents = fs::read_to_string(workspace.join(".env")).unwrap();
        assert!(contents.contains("# local settings\nSECRET=keep\n"));
        assert!(contents.contains("API_ORIGIN=http://api.fix-auth.myapp.localhost"));
        assert!(contents.contains("WORKER_BIND=127.0.0.1"));
        assert!(contents.contains(&format!("WORKER_TARGET=127.0.0.1:{}", base + 2)));
        assert!(!contents.contains("CHAPPAI_"));

        fs::write(workspace.join(".env.input"), "SECRET=changed\n").unwrap();
        app_with_port_base(&temporary, base)
            .provision(ProvisionOptions {
                path: workspace.clone(),
                project_name: None,
                workspace_name: None,
            })
            .unwrap();
        let contents = fs::read_to_string(workspace.join(".env")).unwrap();
        assert!(contents.contains("SECRET=keep"));
        assert!(!contents.contains("SECRET=changed"));
    }

    #[test]
    fn one_process_can_use_multiple_chappai_service_endpoints() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let base = crate::ports::available_test_port_base(&[0, 1]);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            r#"project:
  name: tracing
services:
  jaeger-otlp:
    expose: false
  jaeger-ui:
    expose: true
environment:
  values:
    OTEL_EXPORTER_OTLP_ENDPOINT: http://${services.jaeger-otlp.target}
    JAEGER_OTLP_HTTP_PORT: ${services.jaeger-otlp.port}
    JAEGER_UI_PORT: ${services.jaeger-ui.port}
"#,
        )
        .unwrap();

        let result = app_with_port_base(&temporary, base)
            .provision(ProvisionOptions {
                path: workspace.clone(),
                project_name: None,
                workspace_name: None,
            })
            .unwrap();
        let collector = result
            .services
            .iter()
            .find(|service| service.name == "jaeger-otlp")
            .unwrap();
        let ui = result
            .services
            .iter()
            .find(|service| service.name == "jaeger-ui")
            .unwrap();
        let contents = fs::read_to_string(workspace.join(".env")).unwrap();

        assert!(collector.aliases.is_empty());
        assert!(!ui.aliases.is_empty());
        assert_ne!(collector.port, ui.port);
        assert!(contents.contains(&format!(
            "OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:{}",
            collector.port
        )));
        assert!(contents.contains(&format!("JAEGER_OTLP_HTTP_PORT={}", collector.port)));
        assert!(contents.contains(&format!("JAEGER_UI_PORT={}", ui.port)));
    }

    #[test]
    fn shared_service_does_not_belong_to_a_workspace() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let service = app(&temporary)
            .add_shared_service(SharedServiceOptions {
                name: "OpenCode".into(),
                port: Some(4096),
                target_host: "127.0.0.1".into(),
                aliases: Vec::new(),
                remote_aliases: Vec::new(),
                expose: true,
            })
            .unwrap();
        assert_eq!(service.workspace_id, None);
        assert_eq!(service.aliases[0].hostname, "opencode.localhost");
    }

    #[test]
    fn groups_workspace_blocks_within_stable_project_blocks() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let base = crate::ports::available_test_port_base(&[0, 10, 100]);
        let app = app_with_port_base(&temporary, base);
        let cases = [
            ("one-a", "one", "a", base),
            ("one-b", "one", "b", base + 10),
            ("two-a", "two", "a", base + 100),
        ];

        for (directory, project, workspace, expected_port) in cases {
            let path = temporary.path().join(directory);
            fs::create_dir(&path).unwrap();
            fs::write(
                path.join("chappai.yaml"),
                format!(
                    "project:\n  name: {project}\nworkspace:\n  name: {workspace}\nservices:\n  web:\n    expose: true\n"
                ),
            )
            .unwrap();
            let result = app
                .provision(ProvisionOptions {
                    path,
                    project_name: None,
                    workspace_name: None,
                })
                .unwrap();
            assert_eq!(result.services[0].port, expected_port);
        }
    }

    #[test]
    fn provisioning_a_git_worktree_keeps_the_original_project_name_and_port_block() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let base = crate::ports::available_test_port_base(&[0, 10]);
        let app = app_with_port_base(&temporary, base);
        let primary = temporary.path().join("hollow-sphere");
        let secondary = temporary.path().join("hollow-sphere-2");
        fs::create_dir(&primary).unwrap();
        fs::write(
            primary.join("chappai.yaml"),
            "services:\n  web:\n    expose: true\n",
        )
        .unwrap();
        assert!(
            Command::new("git")
                .args(["init", "--initial-branch", "main"])
                .arg(&primary)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["-C", primary.to_str().unwrap(), "add", "chappai.yaml"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-C",
                    primary.to_str().unwrap(),
                    "-c",
                    "user.name=Test User",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-m",
                    "initial",
                ])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-C",
                    primary.to_str().unwrap(),
                    "worktree",
                    "add",
                    "-b",
                    "shield-effect"
                ])
                .arg(&secondary)
                .status()
                .unwrap()
                .success()
        );

        let primary_result = app
            .provision(ProvisionOptions {
                path: primary,
                project_name: None,
                workspace_name: None,
            })
            .unwrap();
        let secondary_result = app
            .provision(ProvisionOptions {
                path: secondary,
                project_name: None,
                workspace_name: None,
            })
            .unwrap();
        let registry = app.store.read().unwrap();

        assert_eq!(registry.projects.len(), 1);
        assert_eq!(registry.projects[0].name, "hollow-sphere");
        assert_eq!(registry.workspaces.len(), 2);
        assert_eq!(primary_result.services[0].port, base);
        assert_eq!(secondary_result.services[0].port, base + 10);
        assert_eq!(
            secondary_result.services[0].aliases[0].hostname,
            "web.shield-effect.hollow-sphere.localhost"
        );
    }

    #[test]
    fn stale_cleanup_preserves_shared_services() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            "services:\n  web:\n    expose: true\n",
        )
        .unwrap();
        app.provision(ProvisionOptions {
            path: workspace.clone(),
            project_name: Some("demo".into()),
            workspace_name: Some("default".into()),
        })
        .unwrap();
        app.add_shared_service(SharedServiceOptions {
            name: "opencode".into(),
            port: Some(39001),
            target_host: "127.0.0.1".into(),
            aliases: Vec::new(),
            remote_aliases: Vec::new(),
            expose: true,
        })
        .unwrap();
        fs::remove_dir_all(&workspace).unwrap();

        assert_eq!(app.cleanup_stale().unwrap(), (1, 1));
        let registry = app.store.read().unwrap();
        assert_eq!(registry.services.len(), 1);
        assert_eq!(registry.services[0].name, "opencode");
        assert!(registry.services[0].workspace_id.is_none());
    }

    #[test]
    fn invalid_environment_template_does_not_commit_registry_state() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            "services:\n  web: {}\nenvironment:\n  values:\n    BAD: ${services.missing.port}\n",
        )
        .unwrap();

        assert!(
            app.provision(ProvisionOptions {
                path: workspace,
                project_name: Some("demo".into()),
                workspace_name: Some("default".into()),
            })
            .is_err()
        );
        let registry = app.store.read().unwrap();
        assert!(registry.projects.is_empty());
        assert!(registry.workspaces.is_empty());
        assert!(registry.services.is_empty());
    }

    #[test]
    fn route_host_is_rejected_for_an_unrouted_service() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            "services:\n  worker: {}\nenvironment:\n  values:\n    WORKER_HOST: ${services.worker.host}\n",
        )
        .unwrap();

        let error = app
            .provision(ProvisionOptions {
                path: workspace,
                project_name: Some("demo".into()),
                workspace_name: Some("default".into()),
            })
            .unwrap_err();
        assert!(format!("{error:#}").contains("has no route"));
        assert!(app.store.read().unwrap().services.is_empty());
    }

    #[test]
    fn explicit_port_zero_is_rejected() {
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let result = app.add_shared_service(SharedServiceOptions {
            name: "invalid".into(),
            port: Some(0),
            target_host: "127.0.0.1".into(),
            aliases: Vec::new(),
            remote_aliases: Vec::new(),
            expose: false,
        });
        assert!(result.is_err());
    }

    #[test]
    fn workspace_identity_survives_git_initialization_and_remote_changes() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            "services:\n  web:\n    expose: true\n",
        )
        .unwrap();
        app.provision(ProvisionOptions {
            path: workspace.clone(),
            project_name: None,
            workspace_name: None,
        })
        .unwrap();
        assert!(
            Command::new("git")
                .arg("init")
                .arg(&workspace)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["-C", workspace.to_str().unwrap(), "remote", "add", "origin"])
                .arg("https://user:secret@example.com/acme/app.git")
                .status()
                .unwrap()
                .success()
        );

        app.provision(ProvisionOptions {
            path: workspace,
            project_name: None,
            workspace_name: None,
        })
        .unwrap();
        let registry = app.store.read().unwrap();
        assert_eq!(registry.projects.len(), 1);
        assert_eq!(registry.workspaces.len(), 1);
        assert_eq!(
            registry.workspaces[0]
                .git
                .as_ref()
                .unwrap()
                .remote_url
                .as_deref(),
            Some("https://example.com/acme/app")
        );
        assert!(!serde_json::to_string(&registry).unwrap().contains("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_environment_parent_does_not_commit_registry_state() {
        use std::os::unix::fs::symlink;

        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let workspace = temporary.path().join("workspace");
        let outside = temporary.path().join("outside");
        fs::create_dir(&workspace).unwrap();
        fs::create_dir(&outside).unwrap();
        symlink(&outside, workspace.join("linked")).unwrap();
        fs::write(
            workspace.join("chappai.yaml"),
            "environment:\n  output: linked/dev.env\nservices:\n  web: {}\n",
        )
        .unwrap();

        assert!(
            app.provision(ProvisionOptions {
                path: workspace,
                project_name: Some("demo".into()),
                workspace_name: Some("default".into()),
            })
            .is_err()
        );
        assert!(app.store.read().unwrap().services.is_empty());
    }

    #[test]
    fn reprovision_migrates_credential_bearing_project_keys() {
        let _guard = crate::ports::port_test_guard();
        let temporary = tempfile::tempdir().unwrap();
        let app = app(&temporary);
        let workspace = temporary.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("chappai.yaml"), "services:\n  web: {}\n").unwrap();
        app.provision(ProvisionOptions {
            path: workspace.clone(),
            project_name: Some("demo".into()),
            workspace_name: None,
        })
        .unwrap();
        app.store
            .update(|registry| {
                registry.projects[0].key =
                    "git:https://user:secret@example.com/acme/app.git".into();
                Ok(())
            })
            .unwrap();

        app.provision(ProvisionOptions {
            path: workspace,
            project_name: Some("demo".into()),
            workspace_name: None,
        })
        .unwrap();
        let registry = app.store.read().unwrap();
        assert_eq!(registry.projects.len(), 1);
        assert_eq!(registry.projects[0].key, "git:example.com/acme/app");
        assert!(!serde_json::to_string(&registry).unwrap().contains("secret"));
    }
}
