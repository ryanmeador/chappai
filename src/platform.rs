use anyhow::{Context, Result, bail};
use std::process::Command;

pub fn open_url(url: &str) -> Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "linux") {
        "xdg-open"
    } else {
        bail!("opening URLs is not supported on this platform");
    };
    let status = Command::new(program)
        .arg(url)
        .status()
        .with_context(|| format!("run {program}"))?;
    if !status.success() {
        bail!("{program} exited with {status}");
    }
    Ok(())
}
