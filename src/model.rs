use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const REGISTRY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Registry {
    pub schema_version: u32,
    #[serde(default)]
    pub settings: RegistrySettings,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub services: Vec<Service>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            schema_version: REGISTRY_SCHEMA_VERSION,
            settings: RegistrySettings::default(),
            projects: Vec::new(),
            workspaces: Vec::new(),
            services: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct RegistrySettings {
    #[serde(default)]
    pub ports: PortLayout,
    #[serde(default)]
    pub caddy: CaddySettings,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PortLayout {
    pub base: u16,
    pub primary_end: u16,
    pub project_stride: u16,
    pub worktree_stride: u16,
    pub fallback_base: u16,
    pub fallback_end: u16,
}

impl Default for PortLayout {
    fn default() -> Self {
        Self {
            base: 3000,
            primary_end: 9999,
            project_stride: 100,
            worktree_stride: 10,
            fallback_base: 40000,
            fallback_end: 59999,
        }
    }
}

impl PortLayout {
    pub fn validate(&self) -> Result<()> {
        if self.base == 0 || self.fallback_base == 0 {
            bail!("port ranges cannot include port zero");
        }
        if self.base > self.primary_end {
            bail!("primary port range is invalid");
        }
        if self.fallback_base > self.fallback_end {
            bail!("fallback port range is invalid");
        }
        if self.project_stride == 0 || self.worktree_stride == 0 {
            bail!("port strides must be greater than zero");
        }
        if self.project_stride < self.worktree_stride {
            bail!("project stride must be at least the worktree stride");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaddySettings {
    #[serde(default = "default_caddy_admin_url")]
    pub admin_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_origin: Option<String>,
}

impl Default for CaddySettings {
    fn default() -> Self {
        Self {
            admin_url: default_caddy_admin_url(),
            server: None,
            public_origin: None,
            resolved_server: None,
            resolved_origin: None,
        }
    }
}

fn default_caddy_admin_url() -> String {
    "http://localhost:2019".to_owned()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Project {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub slot: Option<u16>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Workspace {
    pub id: Uuid,
    pub key: String,
    pub project_id: Uuid,
    pub name: String,
    pub path: String,
    pub slot: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitMetadata>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GitMetadata {
    pub common_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    Local,
    Remote,
    None,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Service {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Uuid>,
    pub name: String,
    pub port: u16,
    pub target_host: String,
    pub primary_port: bool,
    #[serde(default)]
    pub aliases: Vec<Alias>,
    pub exposure: Exposure,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<HealthCheck>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Alias {
    pub hostname: String,
    pub local_only: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HealthCheck {
    Tcp,
    Http { path: String },
}
