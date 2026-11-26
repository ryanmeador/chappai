use crate::config::{EnvironmentConfig, ProjectConfig};
use crate::git;
use crate::model::{Project, Service, Workspace};
use crate::url_parse::ParsedUrl;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashSet};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    Preserve,
    ResetFromMain,
}

pub fn write(
    root: &Path,
    config: &ProjectConfig,
    project: &Project,
    workspace: &Workspace,
    services: &[Service],
    origin_template: Option<&str>,
    mode: SourceMode,
) -> Result<PathBuf> {
    let destination = destination(root, config)?;
    let parent = destination
        .parent()
        .context("environment file has no parent")?;
    ensure_within_root(root, parent)?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("create environment directory {}", parent.display()))?;
    ensure_within_root(root, parent)?;

    let source = read_source(root, config, &destination, mode)?;
    let values = render(config, project, workspace, services, origin_template)?;
    let contents = merge(&source, &values)?;
    let existing_permissions = destination
        .metadata()
        .ok()
        .map(|metadata| metadata.permissions());
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temporary file in {}", parent.display()))?;
    if let Some(permissions) = existing_permissions {
        temporary.as_file().set_permissions(permissions)?;
    }
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        writer.write_all(contents.as_bytes())?;
        writer.flush()?;
    }
    temporary.as_file().sync_all()?;
    temporary
        .persist(&destination)
        .map_err(|error| error.error)
        .with_context(|| format!("replace {}", destination.display()))?;
    Ok(destination)
}

pub fn validate(
    root: &Path,
    config: &ProjectConfig,
    project: &Project,
    workspace: &Workspace,
    services: &[Service],
    origin_template: Option<&str>,
) -> Result<()> {
    let destination = destination(root, config)?;
    let parent = destination
        .parent()
        .context("environment file has no parent")?;
    ensure_within_root(root, parent)?;
    let source = read_source(root, config, &destination, SourceMode::Preserve)?;
    let values = render(config, project, workspace, services, origin_template)?;
    merge(&source, &values)?;
    Ok(())
}

fn destination(root: &Path, config: &ProjectConfig) -> Result<PathBuf> {
    validate_relative_path(&config.environment.output)?;
    validate_relative_path(&config.environment.input)?;
    let output = normalize_relative_path(&config.environment.output);
    let input = normalize_relative_path(&config.environment.input);
    if output == input {
        bail!("environment input and output files must be different");
    }
    let destination = root.join(output);
    if destination
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        bail!("environment output cannot be a symbolic link");
    }
    Ok(destination)
}

fn normalize_relative_path(path: &Path) -> PathBuf {
    path.components()
        .filter_map(|component| match component {
            std::path::Component::Normal(value) => Some(value),
            _ => None,
        })
        .collect()
}

fn read_source(
    root: &Path,
    config: &ProjectConfig,
    destination: &Path,
    mode: SourceMode,
) -> Result<String> {
    let reset = mode == SourceMode::ResetFromMain;
    if !reset && destination.try_exists()? {
        ensure_within_root(root, destination)?;
        return std::fs::read_to_string(destination)
            .with_context(|| format!("read {}", destination.display()));
    }
    if let Some(main) = git::main_worktree(root) {
        let main_config = main.join("chappai.yaml");
        let output = if main_config.try_exists()? {
            ensure_within_root(&main, &main_config)?;
            ProjectConfig::load(&main_config)?.environment.output
        } else {
            EnvironmentConfig::default().output
        };
        validate_relative_path(&output)?;
        let source = main.join(normalize_relative_path(&output));
        ensure_within_root(&main, &source)?;
        match source.metadata() {
            Ok(metadata) if metadata.is_file() => {
                return std::fs::read_to_string(&source)
                    .with_context(|| format!("read {}", source.display()));
            }
            Ok(_) => bail!(
                "main worktree environment source is not a file: {}",
                source.display()
            ),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error).with_context(|| format!("inspect {}", source.display()));
            }
            Err(_) if reset => {
                bail!(
                    "main worktree environment file does not exist: {}",
                    source.display()
                );
            }
            Err(_) => {}
        }
    } else if reset {
        bail!("--reset-from-main requires a linked Git worktree with a main checkout");
    }

    let source = root.join(normalize_relative_path(&config.environment.input));
    ensure_within_root(root, &source)?;
    if !source.try_exists()? {
        return Ok(String::new());
    }
    std::fs::read_to_string(&source).with_context(|| format!("read {}", source.display()))
}

fn validate_relative_path(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir
            )
        })
    {
        bail!("environment files must stay within the workspace");
    }
    Ok(())
}

fn ensure_within_root(root: &Path, path: &Path) -> Result<()> {
    let canonical_root = std::fs::canonicalize(root)
        .with_context(|| format!("resolve workspace root {}", root.display()))?;
    let mut existing = path;
    while !existing.exists() {
        existing = existing
            .parent()
            .context("environment path has no existing ancestor")?;
    }
    let canonical_path = std::fs::canonicalize(existing)
        .with_context(|| format!("resolve environment path {}", existing.display()))?;
    if !canonical_path.starts_with(&canonical_root) {
        bail!("environment files must stay within the workspace");
    }
    Ok(())
}

fn render(
    config: &ProjectConfig,
    project: &Project,
    workspace: &Workspace,
    services: &[Service],
    origin_template: Option<&str>,
) -> Result<BTreeMap<String, String>> {
    let mut context = BTreeMap::new();
    let mut unrouted = HashSet::new();
    context.insert("project.name".to_owned(), project.name.clone());
    context.insert("workspace.name".to_owned(), workspace.name.clone());
    context.insert("workspace.root".to_owned(), workspace.path.clone());

    for service in services {
        let prefix = format!("services.{}", service.name);
        context.insert(format!("{prefix}.port"), service.port.to_string());
        context.insert(format!("{prefix}.target_host"), service.target_host.clone());
        context.insert(
            format!("{prefix}.target"),
            format!("{}:{}", service.target_host, service.port),
        );
        if let Some(alias) = service.aliases.first() {
            context.insert(
                format!("{prefix}.host"),
                route_host(&alias.hostname, origin_template)?,
            );
        } else {
            unrouted.insert(service.name.clone());
        }
    }

    config
        .environment
        .values
        .iter()
        .map(|(key, template)| {
            validate_key(key)?;
            let value = interpolate(template, &context).with_context(|| {
                if let Some(service) = referenced_unrouted_host(template, &unrouted) {
                    format!("service {service} has no route, so its host is unavailable")
                } else {
                    format!("render environment variable {key}")
                }
            })?;
            Ok((key.clone(), value))
        })
        .collect()
}

fn route_host(hostname: &str, origin_template: Option<&str>) -> Result<String> {
    let origin = origin_template
        .unwrap_or("http://{host}")
        .replace("{host}", hostname);
    Ok(ParsedUrl::parse(&origin)
        .context("parse Caddy route origin")?
        .canonical_authority())
}

fn referenced_unrouted_host<'a>(template: &str, unrouted: &'a HashSet<String>) -> Option<&'a str> {
    unrouted.iter().find_map(|service| {
        template
            .contains(&format!("${{services.{service}.host}}"))
            .then_some(service.as_str())
    })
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

fn merge(source: &str, values: &BTreeMap<String, String>) -> Result<String> {
    let mut output = String::with_capacity(source.len() + values.len() * 32);
    let mut replaced = HashSet::new();
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut unmanaged_multiline = None;

    for raw_line in source.split_inclusive('\n') {
        let (line, ending) = split_line_ending(raw_line);
        if let Some((quote, escaped)) = unmanaged_multiline.as_mut() {
            output.push_str(raw_line);
            if closes_quote(line, *quote, escaped) {
                unmanaged_multiline = None;
            }
            continue;
        }
        if let Some((key, value)) = assignment(line)
            && values.contains_key(key)
        {
            if !replaced.insert(key.to_owned()) {
                bail!("environment variable {key} is defined more than once");
            }
            if unclosed_quote(value).is_some() {
                bail!("managed environment variable {key} has a multiline value");
            }
            output.push_str(key);
            output.push('=');
            output.push_str(&quote_dotenv(&values[key]));
            output.push_str(ending);
            continue;
        }
        if let Some((_, value)) = assignment(line) {
            unmanaged_multiline = unclosed_quote(value);
        }
        output.push_str(raw_line);
    }
    if unmanaged_multiline.is_some() {
        bail!("environment input contains an unterminated multiline value");
    }

    for (key, value) in values {
        if replaced.contains(key) {
            continue;
        }
        if !output.is_empty() && !output.ends_with('\n') {
            output.push_str(newline);
        }
        output.push_str(key);
        output.push('=');
        output.push_str(&quote_dotenv(value));
        output.push_str(newline);
    }
    Ok(output)
}

fn split_line_ending(line: &str) -> (&str, &str) {
    if let Some(line) = line.strip_suffix("\r\n") {
        (line, "\r\n")
    } else if let Some(line) = line.strip_suffix('\n') {
        (line, "\n")
    } else {
        (line, "")
    }
}

fn assignment(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    validate_key(key).ok()?;
    Some((key, value.trim_start()))
}

fn validate_key(key: &str) -> Result<()> {
    let mut characters = key.chars();
    if !characters
        .next()
        .is_some_and(|character| character == '_' || character.is_ascii_alphabetic())
        || !characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
    {
        bail!("invalid environment variable name {key:?}");
    }
    Ok(())
}

fn unclosed_quote(value: &str) -> Option<(char, bool)> {
    let quote = value
        .chars()
        .next()
        .filter(|quote| matches!(quote, '\'' | '"'))?;
    let mut escaped = false;
    if closes_quote(&value[quote.len_utf8()..], quote, &mut escaped) {
        None
    } else {
        Some((quote, escaped))
    }
}

fn closes_quote(value: &str, quote: char, escaped: &mut bool) -> bool {
    for character in value.chars() {
        if quote == '"' && character == '\\' && !*escaped {
            *escaped = true;
            continue;
        }
        if character == quote && !*escaped {
            return true;
        }
        *escaped = false;
    }
    false
}

fn quote_dotenv(value: &str) -> String {
    if value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "_./:-".contains(character))
    {
        value.to_owned()
    } else {
        format!(
            "\"{}\"",
            value
                .replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
                .replace('"', "\\\"")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_preserves_unmanaged_content_and_replaces_only_configured_keys() {
        let values = BTreeMap::from([
            ("API_PORT".to_owned(), "3000".to_owned()),
            ("API_URL".to_owned(), "http://api.localhost".to_owned()),
        ]);
        let source = "# local settings\nSECRET=keep\nexport API_URL=http://old\n";
        assert_eq!(
            merge(source, &values).unwrap(),
            "# local settings\nSECRET=keep\nAPI_URL=http://api.localhost\nAPI_PORT=3000\n"
        );
    }

    #[test]
    fn merge_rejects_duplicate_and_multiline_managed_values() {
        let values = BTreeMap::from([("API_URL".to_owned(), "new".to_owned())]);
        assert!(merge("API_URL=one\nAPI_URL=two\n", &values).is_err());
        assert!(merge("API_URL=\"first line\nsecond line\"\n", &values).is_err());
    }

    #[test]
    fn merge_preserves_managed_looking_lines_inside_unmanaged_multiline_values() {
        let values = BTreeMap::from([("API_URL".to_owned(), "new".to_owned())]);
        let source = "SECRET=\"first\nAPI_URL=embedded\nlast\"\nAPI_URL=old\n";
        assert_eq!(
            merge(source, &values).unwrap(),
            "SECRET=\"first\nAPI_URL=embedded\nlast\"\nAPI_URL=new\n"
        );
    }

    #[test]
    fn merge_rejects_an_unterminated_unmanaged_multiline_value() {
        let values = BTreeMap::from([("API_URL".to_owned(), "new".to_owned())]);
        assert!(merge("SECRET=\"unterminated\n", &values).is_err());
    }

    #[test]
    fn merge_leaves_keys_removed_from_configuration_untouched() {
        let values = BTreeMap::from([("CURRENT".to_owned(), "new".to_owned())]);
        assert_eq!(
            merge("PREVIOUS=keep\nCURRENT=old\n", &values).unwrap(),
            "PREVIOUS=keep\nCURRENT=new\n"
        );
    }

    #[test]
    fn merge_preserves_crlf_and_a_missing_final_newline() {
        let values = BTreeMap::from([("PORT".to_owned(), "3000".to_owned())]);
        assert_eq!(
            merge("NAME=demo\r\n", &values).unwrap(),
            "NAME=demo\r\nPORT=3000\r\n"
        );
        assert_eq!(merge("PORT=old", &values).unwrap(), "PORT=3000");
    }

    #[test]
    fn normalized_equivalent_input_and_output_paths_are_rejected() {
        let temporary = tempfile::tempdir().unwrap();
        let config: ProjectConfig = serde_yaml::from_str(
            "services:\n  api: {}\nenvironment:\n  output: .env\n  input: ./.env\n",
        )
        .unwrap();
        assert!(destination(temporary.path(), &config).is_err());
    }

    #[test]
    fn route_host_includes_only_nonstandard_gateway_ports() {
        assert_eq!(
            route_host("api.localhost", Some("https://{host}")).unwrap(),
            "api.localhost"
        );
        assert_eq!(
            route_host("api.localhost", Some("http://{host}:8080")).unwrap(),
            "api.localhost:8080"
        );
    }

    #[test]
    fn interpolation_rejects_unknown_values() {
        let error = interpolate("${services.missing.port}", &BTreeMap::new()).unwrap_err();
        assert!(error.to_string().contains("unknown template value"));
    }

    #[test]
    fn dotenv_values_are_safely_quoted() {
        assert_eq!(quote_dotenv("hello world"), "\"hello world\"");
        assert_eq!(quote_dotenv("http://api.localhost"), "http://api.localhost");
        assert_eq!(quote_dotenv("one\ntwo"), "\"one\\ntwo\"");
    }

    #[test]
    fn environment_file_cannot_escape_the_workspace() {
        assert!(validate_relative_path(Path::new("../secrets")).is_err());
        assert!(validate_relative_path(Path::new("/tmp/secrets")).is_err());
        assert!(validate_relative_path(Path::new("config/dev.env")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn environment_file_cannot_escape_through_a_symlink() {
        use std::os::unix::fs::symlink;

        let temporary = tempfile::tempdir().unwrap();
        let workspace = temporary.path().join("workspace");
        let outside = temporary.path().join("outside");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::create_dir(&outside).unwrap();
        symlink(&outside, workspace.join("linked")).unwrap();
        assert!(ensure_within_root(&workspace, &workspace.join("linked")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn environment_output_cannot_replace_a_symlink() {
        use std::os::unix::fs::symlink;

        let temporary = tempfile::tempdir().unwrap();
        let workspace = temporary.path();
        std::fs::write(workspace.join(".env.local"), "SECRET=keep\n").unwrap();
        symlink(".env.local", workspace.join(".env")).unwrap();
        let config: ProjectConfig = serde_yaml::from_str("services:\n  api: {}\n").unwrap();
        assert!(destination(workspace, &config).is_err());
        assert_eq!(
            std::fs::read_to_string(workspace.join(".env.local")).unwrap(),
            "SECRET=keep\n"
        );
    }
}
