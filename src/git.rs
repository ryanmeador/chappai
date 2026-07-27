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
    let remote_url = command(path, &["config", "--get", "remote.origin.url"])
        .map(|remote| sanitize_remote(&remote));
    Some(GitContext {
        root,
        branch,
        metadata: GitMetadata {
            common_dir,
            remote_url,
        },
    })
}

pub fn sanitize_remote(remote: &str) -> String {
    let remote = remote.trim();
    if !remote.contains("://")
        && let Some((user_host, path)) = remote.split_once(':')
        && user_host.contains('@')
    {
        let host = user_host.rsplit('@').next().unwrap_or(user_host);
        return format!(
            "{}/{}",
            host.to_ascii_lowercase(),
            path.trim_start_matches('/').trim_end_matches(".git")
        );
    }
    if let Ok(mut url) = reqwest::Url::parse(remote) {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_query(None);
        url.set_fragment(None);
        if let Some(host) = url.host_str().map(str::to_ascii_lowercase) {
            let _ = url.set_host(Some(&host));
        }
        let path = url
            .path()
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .to_owned();
        url.set_path(&path);
        return url.to_string().trim_end_matches('/').to_owned();
    }
    remote
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned()
}

pub fn canonical_remote(remote: &str) -> String {
    let sanitized = sanitize_remote(remote);
    if let Ok(url) = reqwest::Url::parse(&sanitized)
        && let Some(host) = url.host_str()
    {
        let authority = url
            .port()
            .map(|port| format!("{}:{port}", host.to_ascii_lowercase()))
            .unwrap_or_else(|| host.to_ascii_lowercase());
        return format!("{authority}{}", url.path())
            .trim_end_matches('/')
            .to_owned();
    }
    sanitized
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_credentials_and_normalizes_common_remote_forms() {
        assert_eq!(
            sanitize_remote("https://user:token@GitHub.com/Acme/app.git"),
            "https://github.com/Acme/app"
        );
        assert_eq!(
            sanitize_remote("git@GitHub.com:Acme/app.git"),
            "github.com/Acme/app"
        );
        assert_eq!(
            canonical_remote("https://user:token@GitHub.com/Acme/app.git"),
            canonical_remote("git@GitHub.com:Acme/app.git")
        );
        assert_eq!(
            canonical_remote("ssh://git@GitHub.com/Acme/app.git"),
            "github.com/Acme/app"
        );
    }
}
