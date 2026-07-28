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
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    pub version: u32,
    #[serde(default)]
    pub project: NameConfig,
    #[serde(default)]
    pub workspace: NameConfig,
    #[serde(default)]
    pub services: BTreeMap<String, ServiceConfig>,
    #[serde(default)]
    pub environment: EnvironmentConfig,
    #[serde(default)]
    pub commands: CommandsConfig,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandsConfig {
    pub start: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentConfig {
    #[serde(default = "default_env_output")]
    pub output: PathBuf,
    #[serde(default = "default_env_input")]
    pub input: PathBuf,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

impl Default for EnvironmentConfig {
    fn default() -> Self {
        Self {
            output: default_env_output(),
            input: default_env_input(),
            values: BTreeMap::new(),
        }
    }
}

fn default_env_output() -> PathBuf {
    PathBuf::from(".env")
}

fn default_env_input() -> PathBuf {
    PathBuf::from(".env.input")
}

impl ProjectConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let contents =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let version: Version =
            serde_yaml::from_str(&contents).with_context(|| format!("parse {}", path.display()))?;
        if version.version != 2 {
            bail!(
                "unsupported project configuration version {}",
                version.version
            );
        }
        let config: Self =
            serde_yaml::from_str(&contents).with_context(|| format!("parse {}", path.display()))?;
        if config.services.is_empty() {
            bail!("project configuration does not declare any services");
        }
        Ok(config)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameConfig {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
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

    #[test]
    fn project_environment_defaults_to_dotenv_files() {
        let config: ProjectConfig = serde_yaml::from_str(
            "version: 2\nservices:\n  api: {}\nenvironment:\n  values:\n    API_PORT: ${services.api.port}\n",
        )
        .unwrap();
        assert_eq!(config.environment.output, Path::new(".env"));
        assert_eq!(config.environment.input, Path::new(".env.input"));
        assert_eq!(
            config.environment.values["API_PORT"],
            "${services.api.port}"
        );
    }

    #[test]
    fn obsolete_service_env_and_stop_commands_are_rejected() {
        assert!(
            serde_yaml::from_str::<ProjectConfig>(
                "version: 2\nservices:\n  api:\n    env:\n      PORT: 3000\n"
            )
            .is_err()
        );
        assert!(
            serde_yaml::from_str::<ProjectConfig>(
                "version: 2\nservices:\n  api: {}\ncommands:\n  stop: ./bin/stop\n"
            )
            .is_err()
        );
    }

    #[test]
    fn old_project_config_reports_its_unsupported_version_first() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("chappai.yaml");
        std::fs::write(
            &path,
            "version: 1\nservices:\n  api:\n    env:\n      PORT: 3000\n",
        )
        .unwrap();
        let error = ProjectConfig::load(&path).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unsupported project configuration version 1")
        );
    }
}
