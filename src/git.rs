use crate::model::GitMetadata;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct GitContext {
    pub root: PathBuf,
    pub branch: Option<String>,
    pub metadata: GitMetadata,
}

pub fn discover(path: &Path) -> Option<GitContext> {
    let root = command(path, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(root);
    let common_dir = command(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let branch = command(path, &["branch", "--show-current"]).filter(|value| !value.is_empty());
    let remote_url = command(path, &["config", "--get", "remote.origin.url"]);
    Some(GitContext {
        root,
        branch,
        metadata: GitMetadata {
            common_dir,
            remote_url,
        },
    })
}

fn command(path: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(arguments)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
