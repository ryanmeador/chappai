use anyhow::Result;
use chappai::app::{App, ProvisionOptions, SharedServiceOptions};
use chappai::caddy::SyncOptions;
use chappai::dashboard::DashboardOptions;
use chappai::paths::AppPaths;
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
    #[command(name = "command")]
    Run {
        name: String,
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    Caddy {
        #[command(subcommand)]
        command: CaddyCommand,
    },
    Env {
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum WorkspaceCommand {
    Provision(ProvisionArgs),
    Release {
        #[arg(long, default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        no_caddy: bool,
    },
}

#[derive(Debug, Args)]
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
    let app = App::new(paths);

    match cli.command {
        Command::Workspace { command } => match command {
            WorkspaceCommand::Provision(arguments) => {
                let no_caddy = arguments.no_caddy;
                let result = app.provision(ProvisionOptions {
                    path: arguments.path,
                    project_name: arguments.project,
                    workspace_name: arguments.name,
                })?;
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
                        service_url(&service)
                    );
                }
                println!("env\t{}", result.env_path.display());
                if !no_caddy {
                    sync_or_warn(&app);
                }
            }
            WorkspaceCommand::Release { path, no_caddy } => {
                let count = app.release_workspace(&path)?;
                println!("released workspace and {count} services");
                if !no_caddy {
                    sync_or_warn(&app);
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
                println!(
                    "{}\t{}\t{}",
                    service.name,
                    service.port,
                    service_url(&service)
                );
                if !no_caddy {
                    sync_or_warn(&app);
                }
            }
            ServiceCommand::Remove { name, no_caddy } => {
                app.remove_shared_service(&name)?;
                println!("removed {name}");
                if !no_caddy {
                    sync_or_warn(&app);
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
                        service.name, service.state, service.target, service.url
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
                    sync_or_warn(&app);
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
        Command::Run { name, path } => app.run_declared_command(&path, &name)?,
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
        Command::Env { path } => {
            let env_path = app.regenerate_env(&path)?;
            println!("{}", env_path.display());
        }
    }
    Ok(())
}

fn service_url(service: &chappai::model::Service) -> String {
    service
        .aliases
        .first()
        .map(|alias| format!("http://{}", alias.hostname))
        .unwrap_or_else(|| format!("http://{}:{}", service.target_host, service.port))
}

fn sync_or_warn(app: &App) {
    match app.caddy_sync(SyncOptions::default()) {
        Ok(sync) => {
            println!(
                "caddy\t{}\t{} routes\t{} env files",
                sync.origin_template, sync.route_count, sync.env_files_updated
            );
            for warning in sync.warnings {
                eprintln!("warning: {warning}");
            }
        }
        Err(error) => eprintln!("warning: Caddy was not synchronized: {error:#}"),
    }
}
