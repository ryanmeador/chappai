use anyhow::{Result, bail};
use chappai::app::{App, ProvisionOptions, SharedServiceOptions, WorkspaceProbe};
use chappai::caddy::SyncOptions;
use chappai::dashboard::DashboardOptions;
use chappai::env_file::SourceMode;
use chappai::paths::AppPaths;
use chappai::skill::{self, InstallResult};
use chappai::url_parse::ParsedUrl;
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, global = true, env = "CHAPPAI_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true, env = "CHAPPAI_CONFIG_DIR")]
    config_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Convenience command: provision, then replace Chappai with commands.start. Chappai is not a supervisor; use your own scripts to manage services.
    Up(ProvisionArgs),
    Workspace {
        #[command(subcommand)]
        command: WorkspaceCommand,
    },
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    List,
    Status {
        #[arg(long)]
        json: bool,
    },
    Cleanup {
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        no_caddy: bool,
    },
    Open {
        service: String,
        #[arg(long)]
        print: bool,
    },
    Dashboard {
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        no_open: bool,
        #[arg(long)]
        no_caddy: bool,
    },
    Caddy {
        #[command(subcommand)]
        command: CaddyCommand,
    },
    /// Print the chappai.yaml schema, substitutions, and service-routing rules.
    Reference,
    /// Regenerate the workspace environment or list its variable names.
    Env {
        /// Workspace path for regeneration (defaults to the current directory).
        #[arg(long)]
        path: Option<PathBuf>,
        /// Replace this linked worktree's environment with the main worktree's, then reapply managed values. Discards local edits.
        #[arg(long)]
        reset_from_main: bool,
        #[command(subcommand)]
        command: Option<EnvCommand>,
    },
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
}

#[derive(Debug, Subcommand)]
enum EnvCommand {
    /// Print variable names from the workspace environment source, never values.
    Keys {
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum WorkspaceCommand {
    /// Show resolved non-secret ports, direct targets, routed hosts, and URLs for a provisioned workspace.
    Info {
        #[arg(long, default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        json: bool,
        /// Check the health of the workspace's registered services.
        #[arg(long, requires = "json")]
        health: bool,
        /// With --health, report and probe only startup-required services.
        #[arg(long, requires = "health")]
        required_only: bool,
        /// Check assigned TCP ports without running HTTP health checks.
        #[arg(long, requires = "json", conflicts_with = "health")]
        listeners_only: bool,
    },
    /// Assign ports, update the managed environment, and sync routes. Chappai is not a supervisor and does not manage service processes.
    Provision(ProvisionArgs),
    /// Remove a workspace registration and routes. Chappai is not a supervisor and does not manage service processes.
    Release {
        #[arg(long, default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        no_caddy: bool,
    },
}

#[derive(Clone, Debug, Args)]
struct ProvisionArgs {
    #[arg(long, default_value = ".")]
    path: PathBuf,
    #[arg(long)]
    project: Option<String>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    no_caddy: bool,
}

#[derive(Debug, Subcommand)]
enum CaddyCommand {
    Sync(CaddyArgs),
}

#[derive(Debug, Subcommand)]
enum SkillCommand {
    Install {
        /// Directory containing installed agent skills.
        #[arg(long)]
        path: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Args, Default)]
struct CaddyArgs {
    #[arg(long)]
    admin: Option<String>,
    #[arg(long)]
    server: Option<String>,
    #[arg(long)]
    public_origin: Option<String>,
    #[arg(long)]
    allow_remote_admin: bool,
}

#[derive(Debug, Subcommand)]
enum ServiceCommand {
    Add {
        name: String,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long)]
        alias: Vec<String>,
        #[arg(long)]
        remote_alias: Vec<String>,
        #[arg(long)]
        no_expose: bool,
        #[arg(long)]
        no_caddy: bool,
    },
    Remove {
        name: String,
        #[arg(long)]
        no_caddy: bool,
    },
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let mut paths = AppPaths::discover()?;
    if let Some(data_dir) = cli.data_dir {
        paths.data_dir = data_dir;
    }
    if let Some(config_dir) = cli.config_dir {
        paths.config_dir = config_dir;
    }
    let app = App::new(paths.clone());

    match cli.command {
        Command::Up(arguments) => {
            let start = app.prepare_start_command(&arguments.path)?;
            provision_and_print(&app, arguments)?;
            start.exec()?;
        }
        Command::Workspace { command } => match command {
            WorkspaceCommand::Info {
                path,
                json,
                health,
                required_only,
                listeners_only,
            } => {
                let info = if required_only {
                    app.inspect_workspace(&path, WorkspaceProbe::RequiredHealth)?
                } else if listeners_only {
                    app.inspect_workspace(&path, WorkspaceProbe::Listeners)?
                } else if health {
                    app.workspace_info_with_health(&path)?
                } else {
                    app.workspace_info(&path)?
                };
                if json {
                    println!("{}", serde_json::to_string_pretty(&info)?);
                } else {
                    println!(
                        "workspace\t{}.{}\t{}",
                        info.workspace, info.project, info.path
                    );
                    for service in info.services {
                        println!(
                            "service\t{}\t{}\t{}\t{}\t{}",
                            service.name,
                            service.port,
                            service.target,
                            service.host.as_deref().unwrap_or("-"),
                            service.url.as_deref().unwrap_or("-")
                        );
                    }
                }
            }
            WorkspaceCommand::Provision(arguments) => provision_and_print(&app, arguments)?,
            WorkspaceCommand::Release { path, no_caddy } => {
                let count = app.release_workspace(&path)?;
                println!("released workspace and {count} services");
                if !no_caddy {
                    let _ = sync_or_warn(&app);
                }
            }
        },
        Command::Service { command } => match command {
            ServiceCommand::Add {
                name,
                port,
                host,
                alias,
                remote_alias,
                no_expose,
                no_caddy,
            } => {
                let service = app.add_shared_service(SharedServiceOptions {
                    name,
                    port,
                    target_host: host,
                    aliases: alias,
                    remote_aliases: remote_alias,
                    expose: !no_expose,
                })?;
                let origin = if no_caddy { None } else { sync_or_warn(&app) }
                    .or_else(|| app.caddy_origin().ok().flatten());
                println!(
                    "{}\t{}\t{}",
                    service.name,
                    service.port,
                    service_endpoint(&service, origin.as_deref())
                );
            }
            ServiceCommand::Remove { name, no_caddy } => {
                app.remove_shared_service(&name)?;
                println!("removed {name}");
                if !no_caddy {
                    let _ = sync_or_warn(&app);
                }
            }
        },
        Command::List => print!("{}", app.list_text()?),
        Command::Status { json } => {
            let report = app.status()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "caddy\t{}\t{}",
                    if report.caddy.reachable { "up" } else { "down" },
                    if report.caddy.in_sync {
                        "synced"
                    } else {
                        "drift"
                    }
                );
                for workspace in report.workspaces {
                    println!(
                        "workspace\t{}.{}\t{}\t{}",
                        workspace.name,
                        workspace.project,
                        if workspace.stale { "stale" } else { "present" },
                        workspace.path
                    );
                }
                for service in report.services {
                    println!(
                        "service\t{}\t{:?}\t{}\t{}",
                        service.name,
                        service.state,
                        service.target,
                        service.url.as_deref().unwrap_or("-")
                    );
                }
            }
        }
        Command::Cleanup { yes, no_caddy } => {
            let stale = app.stale_workspaces()?;
            if stale.is_empty() {
                println!("no stale workspaces");
            } else if !yes {
                for workspace in stale {
                    println!("would remove\t{}\t{}", workspace.name, workspace.path);
                }
                println!("rerun with --yes to remove stale registrations");
            } else {
                let (workspaces, services) = app.cleanup_stale()?;
                println!("removed {workspaces} workspaces and {services} services");
                if !no_caddy {
                    let _ = sync_or_warn(&app);
                }
            }
        }
        Command::Open { service, print } => {
            let url = app.service_url(&service)?;
            if print {
                println!("{url}");
            } else {
                chappai::platform::open_url(&url)?;
            }
        }
        Command::Dashboard {
            port,
            no_open,
            no_caddy,
        } => {
            chappai::dashboard::run(
                app,
                DashboardOptions {
                    port,
                    open: !no_open,
                    sync_caddy: !no_caddy,
                },
            )?;
        }
        Command::Caddy { command } => match command {
            CaddyCommand::Sync(arguments) => {
                let result = app.caddy_sync(SyncOptions {
                    admin_url: arguments.admin,
                    server: arguments.server,
                    public_origin: arguments.public_origin,
                    allow_remote_admin: arguments.allow_remote_admin,
                })?;
                println!(
                    "synchronized {} routes on {} ({}); refreshed {} env files",
                    result.route_count,
                    result.server,
                    result.origin_template,
                    result.env_files_updated
                );
                for warning in result.warnings {
                    eprintln!("warning: {warning}");
                }
            }
        },
        Command::Reference => print!("{REFERENCE}"),
        Command::Env {
            path: regeneration_path,
            reset_from_main,
            command: Some(EnvCommand::Keys { path }),
        } => {
            if regeneration_path.is_some() || reset_from_main {
                bail!(
                    "use `env keys --path PATH` to select a workspace; `--reset-from-main` is only for regeneration"
                );
            }
            for key in app.environment_keys(&path)? {
                println!("{key}");
            }
        }
        Command::Env {
            path,
            reset_from_main,
            command: None,
        } => {
            let mode = if reset_from_main {
                SourceMode::ResetFromMain
            } else {
                SourceMode::Preserve
            };
            let path = path.as_deref().unwrap_or_else(|| std::path::Path::new("."));
            let env_path = app.regenerate_env(path, mode)?;
            println!("{}", env_path.display());
        }
        Command::Skill { command } => match command {
            SkillCommand::Install { path, force } => {
                match skill::install(&paths, path.as_deref(), force)? {
                    InstallResult::Installed(path) => println!("installed {}", path.display()),
                    InstallResult::Updated(path) => println!("updated {}", path.display()),
                    InstallResult::Current(path) => println!("already current {}", path.display()),
                }
                println!("restart OpenCode to load the skill");
            }
        },
    }
    Ok(())
}

const REFERENCE: &str = r#"Chappai project configuration reference

For collision-free parallel worktrees, every host port bound by every
workspace-specific process must be managed by Chappai. This includes private,
non-HTTP, and auxiliary listeners. Declare one service per listener and pass
every assigned port to the process that binds it; an unmanaged default or
hard-coded port can collide with another worktree. Chappai allocates ports and
routes; it does not start or supervise processes. A process with multiple ports
needs multiple service entries.

Minimal configuration:

services:
  web:
    expose: true
  metrics:
    expose: false
environment:
  values:
    WEB_PORT: ${services.web.port}
    METRICS_PORT: ${services.metrics.port}

Top-level fields: project.name, workspace.name, services, environment, and
commands.start. Service fields: expose, target_host, port, hostname,
remote_aliases, health (type: http with path, or type: tcp), and
required_for_startup (defaults to true; false excludes a service from readiness).

Substitutions:
  ${services.<name>.port}        assigned listener port for every service
  ${services.<name>.target_host} direct target host for every service
  ${services.<name>.target}      direct host:port target for every service
  ${services.<name>.host}        routed host and optional Caddy port; requires expose: true
  ${workspace.name}              resolved workspace name
  ${workspace.root}              absolute workspace root
  ${project.name}                resolved project name

Use ${services.<name>.target} for private direct traffic, for example
http://${services.collector.target}. Set expose: true and use
http://${services.<name>.host} only when traffic should pass through Caddy.
Using .host for an unexposed service is an error.
expose: false still allocates and manages the listener port; it only disables
Caddy routing. Ports used solely inside an isolated container network need no
host allocation, but every published host port does.

Environment defaults: output is .env and input is .env.input. A linked worktree
with no output is seeded from the main worktree's output if available, otherwise
from its own input. Keep secret-bearing environment files Git-ignored. Chappai
updates only values declared in environment.values in an existing output.
`chappai env --reset-from-main` explicitly replaces the linked worktree's
output from the main worktree before reapplying managed values, discarding local
edits. `chappai env` regenerates output. `chappai env keys` prints variable names
from the existing output or its seed source without printing values or writing
files. After provisioning, `chappai workspace info --json` reports resolved
non-secret service metadata.
Add `--health` to check the registered services and report workspace readiness.

Multi-endpoint example (one process, private collector and routed UI):

services:
  jaeger-otlp:
    expose: false
  jaeger-ui:
    expose: true
environment:
  values:
    OTEL_EXPORTER_OTLP_ENDPOINT: http://${services.jaeger-otlp.target}
    JAEGER_OTLP_HTTP_PORT: ${services.jaeger-otlp.port}
    JAEGER_UI_PORT: ${services.jaeger-ui.port}
"#;

fn provision_and_print(app: &App, arguments: ProvisionArgs) -> Result<()> {
    let no_caddy = arguments.no_caddy;
    let result = app.provision(ProvisionOptions {
        path: arguments.path,
        project_name: arguments.project,
        workspace_name: arguments.name,
    })?;
    let origin = if no_caddy { None } else { sync_or_warn(app) }
        .or_else(|| app.caddy_origin().ok().flatten());
    println!(
        "provisioned {}.{} ({} services)",
        result.workspace.name,
        result.project.name,
        result.services.len()
    );
    for service in result.services {
        println!(
            "{}\t{}\t{}",
            service.name,
            service.port,
            service_endpoint(&service, origin.as_deref())
        );
    }
    println!("env\t{}", result.env_path.display());
    Ok(())
}

fn service_endpoint(service: &chappai::model::Service, origin_template: Option<&str>) -> String {
    service
        .aliases
        .first()
        .map(|alias| {
            origin_template
                .and_then(|origin| {
                    ParsedUrl::parse(&origin.replace("{host}", &alias.hostname)).ok()
                })
                .map(|origin| origin.canonical_authority())
                .unwrap_or_else(|| alias.hostname.clone())
        })
        .unwrap_or_else(|| format!("{}:{}", service.target_host, service.port))
}

fn sync_or_warn(app: &App) -> Option<String> {
    match app.caddy_sync(SyncOptions::default()) {
        Ok(sync) => {
            println!(
                "caddy\t{}\t{} routes\t{} env files",
                sync.origin_template, sync.route_count, sync.env_files_updated
            );
            for warning in sync.warnings {
                eprintln!("warning: {warning}");
            }
            Some(sync.origin_template)
        }
        Err(error) => {
            eprintln!("warning: Caddy was not synchronized: {error:#}");
            None
        }
    }
}
