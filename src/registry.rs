use crate::model::{REGISTRY_SCHEMA_VERSION, Registry};
use crate::paths::AppPaths;
use anyhow::{Context, Result, bail};
use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Write};

#[derive(Clone, Debug)]
pub struct RegistryStore {
    paths: AppPaths,
}

impl RegistryStore {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn read(&self) -> Result<Registry> {
        fs::create_dir_all(&self.paths.data_dir)
            .with_context(|| format!("create data directory {}", self.paths.data_dir.display()))?;
        let lock = self.open_lock()?;
        lock.lock_shared().context("lock registry for reading")?;
        let registry = self.read_unlocked();
        FileExt::unlock(&lock).context("unlock registry")?;
        registry
    }

    pub fn update<T>(&self, operation: impl FnOnce(&mut Registry) -> Result<T>) -> Result<T> {
        fs::create_dir_all(&self.paths.data_dir)
            .with_context(|| format!("create data directory {}", self.paths.data_dir.display()))?;
        let lock = self.open_lock()?;
        lock.lock_exclusive().context("lock registry for writing")?;
        let mut registry = self.read_unlocked()?;
        let result = operation(&mut registry)?;
        self.validate(&registry)?;
        self.write_unlocked(&registry)?;
        FileExt::unlock(&lock).context("unlock registry")?;
        Ok(result)
    }

    fn open_lock(&self) -> Result<File> {
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.paths.registry_lock())
            .context("open registry lock file")
    }

    fn read_unlocked(&self) -> Result<Registry> {
        let path = self.paths.registry();
        if !path.exists() {
            return Ok(Registry::default());
        }

        let file = File::open(&path).with_context(|| format!("open {}", path.display()))?;
        let registry: Registry = serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("parse {}", path.display()))?;
        if registry.schema_version != REGISTRY_SCHEMA_VERSION {
            bail!(
                "registry schema {} is not supported by this version (expected {})",
                registry.schema_version,
                REGISTRY_SCHEMA_VERSION
            );
        }
        self.validate(&registry)?;
        Ok(registry)
    }

    fn write_unlocked(&self, registry: &Registry) -> Result<()> {
        let mut temporary = tempfile::NamedTempFile::new_in(&self.paths.data_dir)
            .context("create temporary registry")?;
        {
            let mut writer = BufWriter::new(temporary.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, registry).context("serialize registry")?;
            writer.write_all(b"\n").context("finish registry")?;
            writer.flush().context("flush registry")?;
        }
        temporary.as_file().sync_all().context("sync registry")?;
        temporary
            .persist(self.paths.registry())
            .map_err(|error| error.error)
            .context("replace registry")?;
        Ok(())
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        let ports = &registry.settings.ports;
        if ports.base > ports.primary_end {
            bail!("primary port range is invalid");
        }
        if ports.fallback_base > ports.fallback_end {
            bail!("fallback port range is invalid");
        }
        if ports.project_stride == 0 || ports.worktree_stride == 0 {
            bail!("port strides must be greater than zero");
        }
        if ports.project_stride < ports.worktree_stride {
            bail!("project stride must be at least the worktree stride");
        }

        for (index, service) in registry.services.iter().enumerate() {
            if registry.services[..index]
                .iter()
                .any(|other| other.port == service.port)
            {
                bail!("registry contains duplicate port {}", service.port);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;
    use chrono::Utc;
    use std::sync::Arc;
    use std::thread;
    use uuid::Uuid;

    #[test]
    fn concurrent_updates_are_not_lost() {
        let temporary = tempfile::tempdir().unwrap();
        let store = Arc::new(RegistryStore::new(AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        }));

        let threads: Vec<_> = (0..8)
            .map(|slot| {
                let store = Arc::clone(&store);
                thread::spawn(move || {
                    store
                        .update(|registry| {
                            let now = Utc::now();
                            registry.projects.push(Project {
                                id: Uuid::new_v4(),
                                key: format!("project-{slot}"),
                                name: format!("project-{slot}"),
                                slot: Some(slot),
                                created_at: now,
                                updated_at: now,
                            });
                            Ok(())
                        })
                        .unwrap();
                })
            })
            .collect();

        for thread in threads {
            thread.join().unwrap();
        }

        assert_eq!(store.read().unwrap().projects.len(), 8);
    }
}
