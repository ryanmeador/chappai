use crate::model::{CaddySettings, HealthCheck, PortLayout, RegistrySettings};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GlobalConfig {
    #[serde(default)]
    pub ports: Option<PortConfig>,
    #[serde(default)]
    pub caddy: Option<CaddySettings>,
}

impl GlobalConfig {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        serde_yaml::from_reader(file).with_context(|| format!("parse {}", path.display()))
    }

    pub fn apply_to(&self, settings: &mut RegistrySettings) -> Result<()> {
        if let Some(ports) = &self.ports {
            ports.apply_to(&mut settings.ports);
        }
        if let Some(caddy) = &self.caddy {
            let resolved_server = settings.caddy.resolved_server.clone();
            let resolved_origin = settings.caddy.resolved_origin.clone();
            settings.caddy = caddy.clone();
            settings.caddy.resolved_server = resolved_server;
            settings.caddy.resolved_origin = resolved_origin;
        }
        settings.ports.validate()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PortConfig {
    pub base: Option<u16>,
    pub primary_end: Option<u16>,
    pub project_stride: Option<u16>,
    pub worktree_stride: Option<u16>,
    pub fallback: Option<PortRangeConfig>,
}

impl PortConfig {
    fn apply_to(&self, layout: &mut PortLayout) {
        if let Some(value) = self.base {
            layout.base = value;
        }
        if let Some(value) = self.primary_end {
            layout.primary_end = value;
        }
        if let Some(value) = self.project_stride {
            layout.project_stride = value;
        }
        if let Some(value) = self.worktree_stride {
            layout.worktree_stride = value;
        }
        if let Some(fallback) = &self.fallback {
            if let Some(value) = fallback.base {
                layout.fallback_base = value;
            }
            if let Some(value) = fallback.end {
                layout.fallback_end = value;
            }
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PortRangeConfig {
    pub base: Option<u16>,
    pub end: Option<u16>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProjectConfig {
    pub version: u32,
    #[serde(default)]
    pub project: NameConfig,
    #[serde(default)]
    pub workspace: NameConfig,
    #[serde(default)]
    pub services: BTreeMap<String, ServiceConfig>,
    #[serde(default)]
    pub env_file: Option<PathBuf>,
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
}

impl ProjectConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let config: Self =
            serde_yaml::from_reader(file).with_context(|| format!("parse {}", path.display()))?;
        if config.version != 1 {
            bail!(
                "unsupported project configuration version {}",
                config.version
            );
        }
        if config.services.is_empty() {
            bail!("project configuration does not declare any services");
        }
        Ok(config)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct NameConfig {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ServiceConfig {
    #[serde(default)]
    pub expose: bool,
    #[serde(default = "loopback")]
    pub target_host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default)]
    pub remote_aliases: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub health: Option<HealthCheck>,
}

fn loopback() -> String {
    "127.0.0.1".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_nested_port_configuration_overrides_defaults() {
        let config: GlobalConfig = serde_yaml::from_str(
            r#"ports:
  project_stride: 200
  fallback:
    base: 45000
"#,
        )
        .unwrap();
        let mut settings = RegistrySettings::default();
        config.apply_to(&mut settings).unwrap();
        assert_eq!(settings.ports.base, 3000);
        assert_eq!(settings.ports.project_stride, 200);
        assert_eq!(settings.ports.fallback_base, 45000);
        assert_eq!(settings.ports.fallback_end, 59999);
    }

    #[test]
    fn invalid_port_configuration_returns_an_error() {
        let config: GlobalConfig = serde_yaml::from_str(
            "ports:\n  base: 4000\n  primary_end: 3000\n  project_stride: 0\n",
        )
        .unwrap();
        assert!(config.apply_to(&mut RegistrySettings::default()).is_err());
    }
}
