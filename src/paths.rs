use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub config_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self> {
        let project_dirs = ProjectDirs::from("", "", "chappai")
            .context("could not determine platform application directories")?;

        Ok(Self {
            data_dir: std::env::var_os("CHAPPAI_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| project_dirs.data_dir().to_path_buf()),
            config_dir: std::env::var_os("CHAPPAI_CONFIG_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| project_dirs.config_dir().to_path_buf()),
        })
    }

    pub fn registry(&self) -> PathBuf {
        self.data_dir.join("registry.json")
    }

    pub fn registry_lock(&self) -> PathBuf {
        self.data_dir.join("registry.lock")
    }

    pub fn caddy_lock(&self) -> PathBuf {
        self.data_dir.join("caddy.lock")
    }

    pub fn dashboard_lock(&self) -> PathBuf {
        self.data_dir.join("dashboard.lock")
    }

    pub fn global_config(&self) -> PathBuf {
        self.config_dir.join("config.yaml")
    }

    pub fn skill_installations(&self) -> PathBuf {
        self.data_dir.join("skill-installations.json")
    }
}
