use anyhow::Result;
use chappai::app::{App, ProvisionOptions, SharedServiceOptions};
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
    },
    Remove {
        name: String,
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
            }
            WorkspaceCommand::Release { path } => {
                let count = app.release_workspace(&path)?;
                println!("released workspace and {count} services");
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
            }
            ServiceCommand::Remove { name } => {
                app.remove_shared_service(&name)?;
                println!("removed {name}");
            }
        },
        Command::List => print!("{}", app.list_text()?),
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
