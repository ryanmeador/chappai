use crate::paths::AppPaths;
use anyhow::{Context, Result, bail};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const SKILL: &str = include_str!("../skills/chappai-setup/SKILL.md");
const SKILL_NAME: &str = "chappai-setup";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallResult {
    Installed(PathBuf),
    Updated(PathBuf),
    Current(PathBuf),
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct Installations {
    #[serde(default)]
    skills: Vec<Installation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Installation {
    path: PathBuf,
    version: String,
    sha256: String,
}

pub fn default_directory() -> Result<PathBuf> {
    let base_dirs = BaseDirs::new().context("could not determine the home directory")?;
    Ok(base_dirs.home_dir().join(".agents/skills"))
}

pub fn install(paths: &AppPaths, directory: Option<&Path>, force: bool) -> Result<InstallResult> {
    let directory = match directory {
        Some(directory) => absolute_path(directory)?,
        None => default_directory()?,
    };
    fs::create_dir_all(&directory)
        .with_context(|| format!("create skill directory {}", directory.display()))?;
    let directory = fs::canonicalize(&directory)
        .with_context(|| format!("resolve skill directory {}", directory.display()))?;
    let path = directory.join(SKILL_NAME).join("SKILL.md");
    reject_symlink(&path)?;
    let bundled_hash = hash(SKILL.as_bytes());
    let mut installations = load_installations(&paths.skill_installations())?;

    let existing = match fs::read(&path) {
        Ok(contents) => Some(contents),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let result = match existing {
        None => {
            write_skill(&path)?;
            InstallResult::Installed(path.clone())
        }
        Some(contents) if hash(&contents) == bundled_hash => InstallResult::Current(path.clone()),
        Some(contents) if force || is_managed(&installations, &path, &contents) => {
            write_skill(&path)?;
            InstallResult::Updated(path.clone())
        }
        Some(_) => bail!(
            "{} was modified or was not installed by Chappai; rerun with --force to replace it",
            path.display()
        ),
    };

    record_installation(&mut installations, path.clone(), bundled_hash);
    write_installations(&paths.skill_installations(), &installations)?;
    Ok(result)
}

fn absolute_path(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Ok(std::env::current_dir()
        .context("determine the current directory")?
        .join(path))
}

fn is_managed(installations: &Installations, path: &Path, contents: &[u8]) -> bool {
    let contents_hash = hash(contents);
    installations
        .skills
        .iter()
        .any(|installation| installation.path == path && installation.sha256 == contents_hash)
}

fn record_installation(installations: &mut Installations, path: PathBuf, sha256: String) {
    installations
        .skills
        .retain(|installation| installation.path != path);
    installations.skills.push(Installation {
        path,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        sha256,
    });
}

fn load_installations(path: &Path) -> Result<Installations> {
    match fs::File::open(path) {
        Ok(file) => serde_json::from_reader(file)
            .with_context(|| format!("parse skill installation manifest {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Installations::default()),
        Err(error) => Err(error).with_context(|| format!("open {}", path.display())),
    }
}

fn write_skill(path: &Path) -> Result<()> {
    let parent = path
        .parent()
        .context("skill path has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    reject_symlink(path)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temporary skill in {}", parent.display()))?;
    temporary
        .write_all(SKILL.as_bytes())
        .with_context(|| format!("write {}", path.display()))?;
    temporary
        .persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

fn reject_symlink(path: &Path) -> Result<()> {
    if path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        bail!("skill file cannot be a symbolic link: {}", path.display());
    }
    Ok(())
}

fn write_installations(path: &Path, installations: &Installations) -> Result<()> {
    let parent = path
        .parent()
        .context("manifest path has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temporary manifest in {}", parent.display()))?;
    serde_json::to_writer_pretty(&mut temporary, installations)
        .context("serialize skill manifest")?;
    temporary
        .write_all(b"\n")
        .context("finish skill manifest")?;
    temporary.flush().context("flush skill manifest")?;
    temporary
        .persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

fn hash(contents: &[u8]) -> String {
    format!("{:x}", Sha256::digest(contents))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(temporary: &tempfile::TempDir) -> AppPaths {
        AppPaths {
            data_dir: temporary.path().join("data"),
            config_dir: temporary.path().join("config"),
        }
    }

    #[test]
    fn install_updates_only_an_unmodified_managed_skill() {
        let temporary = tempfile::tempdir().unwrap();
        let paths = paths(&temporary);
        let directory = temporary.path().join("skills");

        assert!(matches!(
            install(&paths, Some(&directory), false).unwrap(),
            InstallResult::Installed(_)
        ));
        let skill_path = fs::canonicalize(&directory)
            .unwrap()
            .join(SKILL_NAME)
            .join("SKILL.md");
        assert_eq!(
            install(&paths, Some(&directory), false).unwrap(),
            InstallResult::Current(skill_path.clone())
        );

        let old_skill = "old bundled skill\n";
        fs::write(&skill_path, old_skill).unwrap();
        let mut installations = load_installations(&paths.skill_installations()).unwrap();
        record_installation(
            &mut installations,
            skill_path.clone(),
            hash(old_skill.as_bytes()),
        );
        write_installations(&paths.skill_installations(), &installations).unwrap();
        assert_eq!(
            install(&paths, Some(&directory), false).unwrap(),
            InstallResult::Updated(skill_path.clone())
        );

        fs::write(&skill_path, "user change\n").unwrap();
        assert!(install(&paths, Some(&directory), false).is_err());
        assert_eq!(
            install(&paths, Some(&directory), true).unwrap(),
            InstallResult::Updated(skill_path.clone())
        );
        assert_eq!(fs::read_to_string(skill_path).unwrap(), SKILL);
    }

    #[test]
    fn install_does_not_replace_an_untracked_skill() {
        let temporary = tempfile::tempdir().unwrap();
        let paths = paths(&temporary);
        let directory = temporary.path().join("skills");
        let skill_path = directory.join(SKILL_NAME).join("SKILL.md");
        fs::create_dir_all(skill_path.parent().unwrap()).unwrap();
        fs::write(&skill_path, "another skill\n").unwrap();

        assert!(install(&paths, Some(&directory), false).is_err());
        assert_eq!(fs::read_to_string(skill_path).unwrap(), "another skill\n");
    }

    #[cfg(unix)]
    #[test]
    fn install_does_not_follow_a_skill_symlink() {
        use std::os::unix::fs::symlink;

        let temporary = tempfile::tempdir().unwrap();
        let paths = paths(&temporary);
        let directory = temporary.path().join("skills");
        let skill_path = directory.join(SKILL_NAME).join("SKILL.md");
        let target = temporary.path().join("target");
        fs::create_dir_all(skill_path.parent().unwrap()).unwrap();
        fs::write(&target, "keep\n").unwrap();
        symlink(&target, &skill_path).unwrap();

        assert!(install(&paths, Some(&directory), true).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "keep\n");
    }
}
