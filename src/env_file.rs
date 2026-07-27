use crate::config::ProjectConfig;
use crate::model::{Project, Service, Workspace};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

pub fn write(
    root: &Path,
    config: &ProjectConfig,
    project: &Project,
    workspace: &Workspace,
    services: &[Service],
    origin_template: Option<&str>,
) -> Result<PathBuf> {
    let destination = root.join(
        config
            .env_file
            .as_deref()
            .unwrap_or_else(|| Path::new(".env.chappai")),
    );
    let parent = destination
        .parent()
        .context("environment file has no parent")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("create environment directory {}", parent.display()))?;

    let values = render(config, project, workspace, services, origin_template)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temporary file in {}", parent.display()))?;
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        for (key, value) in values {
            writeln!(writer, "{key}={}", quote_dotenv(&value))?;
        }
        writer.flush()?;
    }
    temporary.as_file().sync_all()?;
    temporary
        .persist(&destination)
        .map_err(|error| error.error)
        .with_context(|| format!("replace {}", destination.display()))?;
    Ok(destination)
}

fn render(
    config: &ProjectConfig,
    project: &Project,
    workspace: &Workspace,
    services: &[Service],
    origin_template: Option<&str>,
) -> Result<BTreeMap<String, String>> {
    let mut context = BTreeMap::new();
    context.insert("project.name".to_owned(), project.name.clone());
    context.insert("workspace.name".to_owned(), workspace.name.clone());
    let mut values = BTreeMap::new();

    for service in services {
        let prefix = format!("services.{}", service.name);
        let hostname = service
            .aliases
            .first()
            .map(|alias| alias.hostname.clone())
            .unwrap_or_else(|| service.target_host.clone());
        let url = service
            .aliases
            .first()
            .map(|alias| service_url(&alias.hostname, origin_template))
            .unwrap_or_else(|| format!("http://{}:{}", service.target_host, service.port));
        context.insert(format!("{prefix}.port"), service.port.to_string());
        context.insert(format!("{prefix}.host"), hostname.clone());
        context.insert(format!("{prefix}.url"), url.clone());
        context.insert(
            format!("{prefix}.target"),
            format!("{}:{}", service.target_host, service.port),
        );

        let env_prefix = service.name.replace('-', "_").to_ascii_uppercase();
        values.insert(
            format!("CHAPPAI_{env_prefix}_PORT"),
            service.port.to_string(),
        );
        values.insert(format!("CHAPPAI_{env_prefix}_URL"), url);
        values.insert(format!("CHAPPAI_{env_prefix}_HOST"), hostname);
        values.insert(
            format!("CHAPPAI_{env_prefix}_TARGET"),
            format!("{}:{}", service.target_host, service.port),
        );
    }

    for (service_name, service_config) in &config.services {
        for (key, template) in &service_config.env {
            if values.contains_key(key) {
                bail!("environment variable {key} is declared more than once");
            }
            values.insert(
                key.clone(),
                interpolate(template, &context).with_context(|| {
                    format!("render environment variable {key} for service {service_name}")
                })?,
            );
        }
    }
    Ok(values)
}

fn service_url(hostname: &str, origin_template: Option<&str>) -> String {
    origin_template
        .unwrap_or("http://{host}")
        .replace("{host}", hostname)
}

fn interpolate(template: &str, context: &BTreeMap<String, String>) -> Result<String> {
    let mut rendered = String::new();
    let mut remaining = template;
    while let Some(start) = remaining.find("${") {
        rendered.push_str(&remaining[..start]);
        let expression = &remaining[start + 2..];
        let end = expression
            .find('}')
            .context("template expression is missing a closing brace")?;
        let key = &expression[..end];
        rendered.push_str(
            context
                .get(key)
                .with_context(|| format!("unknown template value {key}"))?,
        );
        remaining = &expression[end + 1..];
    }
    rendered.push_str(remaining);
    Ok(rendered)
}

fn quote_dotenv(value: &str) -> String {
    if value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "_./:-".contains(character))
    {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_rejects_unknown_values() {
        let error = interpolate("${services.missing.url}", &BTreeMap::new()).unwrap_err();
        assert!(error.to_string().contains("unknown template value"));
    }

    #[test]
    fn dotenv_values_are_safely_quoted() {
        assert_eq!(quote_dotenv("hello world"), "\"hello world\"");
        assert_eq!(quote_dotenv("http://api.localhost"), "http://api.localhost");
    }
}
