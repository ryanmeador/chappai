use crate::model::GitMetadata;
use crate::url_parse::ParsedUrl;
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

/// Return the main checkout only when `path` belongs to a linked worktree.
pub fn main_worktree(path: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    // Git lists the main worktree first. A bare repository has no main checkout.
    let mut fields = output.stdout.split(|byte| *byte == 0);
    let main = fields.next()?.strip_prefix(b"worktree ")?;
    if fields
        .take_while(|field| !field.is_empty())
        .any(|field| field == b"bare")
    {
        return None;
    }
    let main = Path::new(std::str::from_utf8(main).ok()?)
        .canonicalize()
        .ok()?;
    (main != path.canonicalize().ok()?).then_some(main)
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
    if let Ok(url) = ParsedUrl::parse(remote) {
        let path = url
            .path
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .to_owned();
        return format!("{}://{}{}", url.scheme, url.canonical_authority(), path);
    }
    if let Some((scheme, remainder)) = remote.split_once("://") {
        let authority_end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
        let authority = remainder[..authority_end]
            .rsplit_once('@')
            .map(|(_, authority)| authority)
            .unwrap_or(&remainder[..authority_end]);
        let tail = &remainder[authority_end..];
        let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
        return format!(
            "{}://{}{}",
            scheme.to_ascii_lowercase(),
            authority,
            &tail[..path_end]
        )
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned();
    }
    // Git accepts arbitrary remote strings. Never persist userinfo from an
    // unrecognized form even when it cannot be normalized as a URL.
    if let Some((_, remote)) = remote.rsplit_once('@') {
        return remote
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .to_owned();
    }
    remote
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned()
}

pub fn canonical_remote(remote: &str) -> Option<String> {
    let sanitized = sanitize_remote(remote);
    if let Ok(url) = ParsedUrl::parse(&sanitized) {
        return Some(
            format!("{}{}", url.canonical_authority(), url.path)
                .trim_end_matches('/')
                .to_owned(),
        );
    }
    if !sanitized.is_ascii() {
        return None;
    }
    Some(sanitized.trim_end_matches('/').to_owned())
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
            sanitize_remote("https://user:token@GitHub.com/Acme/app.git?credential=bad"),
            "https://github.com/Acme/app"
        );
        assert_eq!(
            sanitize_remote("https:user:token@example.com/acme/app.git"),
            "example.com/acme/app"
        );
        assert_eq!(
            canonical_remote("https://user:token@GitHub.com/Acme/app.git").unwrap(),
            canonical_remote("git@GitHub.com:Acme/app.git").unwrap()
        );
        assert_eq!(
            canonical_remote("ssh://git@GitHub.com/Acme/app.git").unwrap(),
            "github.com/Acme/app"
        );
        assert_eq!(
            canonical_remote("https://GitHub.com:443/Acme/app.git").unwrap(),
            "github.com/Acme/app"
        );
        assert!(canonical_remote("https://bücher.example/Acme/app.git").is_none());
    }
}
