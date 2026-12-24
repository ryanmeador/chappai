# Chappai

Chappai gives each local development environment its own stable ports and memorable hostnames. It is designed for parallel coding-agent workflows, where every task may run in a separate Git worktree with its own copy of the application.

Provision a worktree and Chappai allocates its ports, generates its environment file, and adds its routes to Caddy:

```text
api.feat-live-search.myapp.localhost -> 127.0.0.1:3000
web.feat-live-search.myapp.localhost -> 127.0.0.1:3001
```

Chappai manages the network identity and configuration of your services, not their processes. Keep starting them with whatever already fits your project: a package script, Docker Compose, Overmind, systemd, launchd, or a terminal command.

For parallel worktrees to be collision-free, Chappai must manage every host port bound by every workspace-specific process in every project. This includes private and auxiliary listeners such as RPC, metrics, debugging, HMR, and telemetry ports, not only browser-facing HTTP servers. Declare one service per listener and pass its assigned port into the process that binds it. An undeclared or hard-coded host port remains outside Chappai's allocation and can collide with another worktree.

## Requirements

- macOS or Linux
- Caddy 2
- Optional: Git for automatic worktree discovery and naming

## Install

### Prebuilt binary

Download the `.tar.gz` archive for your platform and `SHA256SUMS` from the
same [GitHub Release](https://github.com/ryanmeador/chappai/releases).

| Platform | Target in the archive name |
| --- | --- |
| macOS 11+ on Apple Silicon | `aarch64-apple-darwin` |
| macOS 11+ on Intel | `x86_64-apple-darwin` |
| Linux on ARM64 | `aarch64-unknown-linux-musl` |
| Linux on x86-64 | `x86_64-unknown-linux-musl` |

In the download directory, set `archive` to the downloaded filename and run
the checksum command for your OS. Continue only if it reports `OK`.

```sh
archive=chappai-X.Y.Z-x86_64-unknown-linux-musl.tar.gz
# On Linux:
awk -v file="$archive" '$2 == file' SHA256SUMS | sha256sum -c -
# On macOS:
awk -v file="$archive" '$2 == file' SHA256SUMS | shasum -a 256 -c -
```

```sh
tar -xzf "$archive"
mkdir -p "$HOME/.local/bin"
install -m 755 "${archive%.tar.gz}/chappai" "$HOME/.local/bin/chappai"
"$HOME/.local/bin/chappai" --version
```

Add `~/.local/bin` to your `PATH` if it isn't already there. To update, repeat
with the new archive; to uninstall, remove `~/.local/bin/chappai`.
The macOS archives are not notarized. If macOS blocks the downloaded binary,
use the Cargo installation below.

### From crates.io or source

If you have Rust 1.89 or newer, install from
[crates.io](https://crates.io/crates/chappai):

```sh
cargo install --locked chappai
```

To install from a checkout, including before a version is published, run this
from the repository root:

```sh
cargo install --locked --path .
```

To update a crates.io installation, rerun `cargo install --locked chappai`.
To remove a Cargo installation, run `cargo uninstall chappai`.

### OpenCode plugin and setup skill

The [Chappai OpenCode plugin](https://github.com/ryanmeador/chappai/tree/main/integrations/opencode#install)
adds worktree service links and health to OpenCode Desktop 2.6.6 or newer and
Web builds with third-party GUI plugin support. It also exposes the setup skill
and preserves any copy OpenCode already discovers.

If you aren't using the OpenCode plugin, you can install the Chappai setup skill
globally after installing the CLI:

```sh
chappai skill install
```

This installs `chappai-setup` in `~/.agents/skills`, which OpenCode loads automatically and other Agent Skills-compatible tools may also discover. Restart OpenCode after installation. The installer preserves a locally modified skill; use `chappai skill install --force` only when you intend to replace local changes. Use `--path DIR` to install into a different agent skill directory.

To uninstall the skill, remove `~/.agents/skills/chappai-setup` separately.

## Set Up Caddy

Chappai adds hostname routes to a running Caddy HTTP server through Caddy's Admin API. Caddy therefore needs one initial server that establishes where to receive HTTP traffic. For the standard setup, its entire Caddyfile can be:

```caddyfile
:80
```

This creates an HTTP server on port 80 without defining any routes. Chappai owns only its tagged route subtree and leaves any other Caddy configuration intact. Because Caddy listens on all interfaces by default, this setup also supports explicitly configured remote aliases; Chappai's `.localhost` routes still reject clients that are not connecting over loopback.

### macOS with Homebrew

Install Caddy if necessary:

```sh
brew install caddy
```

Homebrew's service reads `$(brew --prefix)/etc/Caddyfile`. This is normally `/opt/homebrew/etc/Caddyfile` on Apple Silicon and `/usr/local/etc/Caddyfile` on Intel macOS. Create that file with the `:80` configuration above, then validate and start it:

```sh
caddy validate --config "$(brew --prefix)/etc/Caddyfile"
brew services start caddy
```

If the service was already started, apply the new Caddyfile with `brew services restart caddy` instead. Check it with `brew services info caddy`; `Running: true` confirms the service is active. If startup fails, inspect `$(brew --prefix)/var/log/caddy.log`; a missing Caddyfile or another process already using port 80 are the most likely causes.

### Linux with systemd

Install Caddy using its official distribution package so that the `caddy` user and `caddy.service` are configured for you. The official service reads `/etc/caddy/Caddyfile` and has permission to listen on port 80. Put the `:80` configuration above in that file, then validate and start it:

```sh
sudo caddy validate --config /etc/caddy/Caddyfile
sudo systemctl enable --now caddy
```

If the service was already running, apply the new Caddyfile with `sudo systemctl restart caddy`. Check it with `systemctl status caddy`. If startup fails, inspect its logs with `journalctl -u caddy --no-pager`; a configuration error or another process already using port 80 are the most likely causes.

A Caddy binary run directly as an ordinary Linux user usually cannot listen on ports below 1024. Prefer the official systemd service. If that is not possible, use `:8080` in your Caddyfile and run `caddy run --config /path/to/Caddyfile`; Chappai will include `:8080` in generated URLs.

Do not start Caddy with bare `caddy run`. Without a Caddyfile or `--config`, that command starts only the Admin API with a blank configuration, so there is no HTTP server for Chappai to manage. Chappai detects and reports both an unavailable Admin API and a reachable but unconfigured Caddy instance when it synchronizes routes.

## Quick Start

### 1. Describe the services

Add `chappai.yaml` at the root of your project:

```yaml
services:
  web:
    expose: true

  api:
    expose: true

  metrics:
    expose: false

environment:
  values:
    WEB_PORT: ${services.web.port}
    API_PORT: ${services.api.port}
    API_URL: http://${services.api.host}
    METRICS_PORT: ${services.metrics.port}

commands:
  start: ./bin/dev
```

Every host listener used by the project must be declared as a service and configured to bind its Chappai-assigned port. Services with `expose: true` also receive a local hostname and Caddy route. `expose: false` still allocates and manages the port; it only keeps that listener off Caddy.

### 2. Provision and start a worktree

From any Git worktree for the project, run:

```sh
chappai up
```

For example, a worktree on branch `feat/live-search` produces names such as:

```text
web.feat-live-search.myapp.localhost
api.feat-live-search.myapp.localhost
```

`up` is a convenience command, not a supervisor. It provisions the workspace, updates `.env`, syncs its Caddy routes, and then replaces Chappai with `commands.start`. The start script remains responsible for loading `.env` in the way the project expects. Chappai does not retain a process to supervise services, and `up`, `workspace provision`, and `workspace release` do not stop or restart them. Continue using the project's own scripts or process manager for stopping, restarting, deploying, and other service lifecycle operations.

If Caddy is temporarily unavailable, startup continues with a warning. Routes can be synced after Caddy is running:

```sh
chappai caddy sync
```

To prepare a workspace without starting it, use the lower-level command:

```sh
chappai workspace provision
```

`workspace release` only removes Chappai's workspace registration and Caddy routes. It does not stop the workspace's processes.

### 3. Inspect or open services

```sh
chappai status
chappai open web
chappai dashboard
```

`status` checks registered targets and Caddy state. `open` launches a service URL, and `dashboard` provides the same registry in a browser.

### Directories without Git

Git is optional. In a regular directory, provide the project and workspace names in `chappai.yaml`:

```yaml
project:
  name: myapp
workspace:
  name: local-demo
```

They can also be supplied while provisioning:

```sh
chappai workspace provision --project myapp --name local-demo
```

## Glossary

- **Project:** a logical application such as `myapp`. A project owns one port block and can contain several workspaces.
- **Workspace:** one independently runnable copy of a project. Usually this is a Git worktree named from its branch, such as `feat-live-search`; it can also be an ordinary directory with an explicit name.
- **Service:** one network listener within a workspace or shared globally, such as `api`, `metrics`, or `opencode`. A service has a target host and port, plus zero or more hostname aliases. A process with several listeners is represented by several services.
- **Shared service:** a service not attached to a workspace, intended to outlive short-lived worktrees, such as a local OpenCode instance.

## Commands

```text
chappai up [--path PATH] [--project NAME] [--name NAME] [--no-caddy]
chappai workspace provision [--path PATH] [--project NAME] [--name NAME] [--no-caddy]
chappai workspace info [--path PATH] [--json [--health [--required-only] | --listeners-only]]
chappai workspace release [--path PATH]
chappai service add NAME [--port PORT] [--host HOST]
chappai service remove NAME
chappai list
chappai status [--json]
chappai cleanup [--yes]
chappai caddy sync
chappai reference
chappai env [--path PATH]
chappai open SERVICE [--print]
chappai dashboard [--port PORT] [--no-open] [--no-caddy]
chappai skill install [--path DIR] [--force]
```

`workspace info` reports the current workspace's project, service ports, target hosts, routed hosts, and URLs without reading or printing `.env`. Use `--json` for coding-agent integrations; add `--health` for per-service health and listener status, plus the workspace-level `ready` verdict.
Add `--required-only` to `--health` to probe only required services. Use
`--json --listeners-only` to check all assigned TCP ports without running HTTP
health checks.

`reference` prints the distributed `chappai.yaml` schema, environment substitutions, and routing rules. It is available without a project directory, a source checkout, or Caddy.

Shared services are persistent and do not belong to a workspace:

```sh
chappai service add opencode --port 4096
chappai service add qwen --port 8081 --alias qwen.llama.localhost
```

### Persistent dashboard

The dashboard runs in the foreground and can be supervised by launchd, systemd, or another process manager. Disable its interactive browser launch and choose a stable port in the service definition:

```sh
chappai dashboard --no-open --port 3999
```

Only one dashboard can use a Chappai data directory at a time. The running process holds `dashboard.lock` and records its routed and loopback URLs there. A later interactive `chappai dashboard` invocation opens the running instance instead of starting another server; with `--no-open`, it prints the running instance and exits successfully. A requested `--port` does not replace an instance that is already running.

The browser reloads the registry every five seconds, so changes made by provisioning and other Chappai commands appear without restarting the dashboard. Editing a workspace's `chappai.yaml` alone does not change the registry; run `chappai up` or `chappai workspace provision` to apply it.

## Port Layout

The default hierarchy is:

```text
project 0:      3000-3099
  workspace 0: 3000-3009
  workspace 1: 3010-3019
project 1:      3100-3199
```

Project, workspace, and service assignments are persisted. Existing services do not move when another registration is released. Overflow and occupied primary ports use the stable fallback range.

Allocation can prevent worktree collisions only for ports Chappai knows about. Each project must declare every host port used by its workspace-specific processes, including listeners that are private, non-HTTP, or ancillary to the main application. The launcher must consume each assigned `${services.<name>.port}` value; merely declaring a service while the process continues to bind a default or hard-coded port does not provide isolation. Ports used only inside an isolated container network do not need host allocation, but every published host port does.

Global configuration lives at `$XDG_CONFIG_HOME/chappai/config.yaml`, normally `~/.config/chappai/config.yaml` on Linux. On macOS it uses the platform Application Support directory.

```yaml
ports:
  base: 3000
  primary_end: 9999
  project_stride: 100
  worktree_stride: 10
  fallback:
    base: 40000
    end: 59999

caddy:
  admin_url: http://localhost:2019
  # server: srv0
  # public_origin: https://{host}
```

Shared services use the fallback range unless given an explicit port.

## Project Configuration

Service fields:

```yaml
services:
  api:
    expose: true
    target_host: 127.0.0.1
    # port: 3000
    # hostname: api.custom.localhost
    # remote_aliases: [api.example.ts.net]
    health:
      type: http
      path: /ready

  web:
    expose: true

environment:
  output: .env
  input: .env.input
  values:
    API_PORT: ${services.api.port}
    API_URL: http://${services.api.host}
```

Health checks power `chappai status` and the dashboard. The HTTP path is an endpoint provided by your application, not by Chappai. A `2xx` or `3xx` response is considered up.

Set `required_for_startup: false` on opt-in services. `chappai workspace info --json --health` still reports their health and listener state, but its top-level `ready` verdict only requires the services marked required (the default) to be registered, listening, and healthy. `chappai up` still hands off to the launcher without waiting.

If the service does not expose a health endpoint, use `type: tcp` or omit `health`; both treat a successful TCP connection as up.

Environment substitutions are declared only in `chappai.yaml`. The available values for an API service in workspace `feat-live-search` of project `myapp` are:

```text
${services.api.port}    -> 3000
${services.api.host}    -> api.feat-live-search.myapp.localhost
${services.api.target_host} -> 127.0.0.1
${services.api.target}  -> 127.0.0.1:3000
${workspace.name}       -> feat-live-search
${workspace.root}       -> /home/dev/worktrees/feat-live-search
${project.name}         -> myapp
```

`port`, `target_host`, and `target` exist for every service. `host` is the routed hostname and optional nonstandard Caddy port; using it for a service without a route is an error. The URL scheme remains explicit in your mapping, as in `http://${services.api.host}`.

Prefer allocated ports. An explicit `port` is appropriate only when a listener cannot be configured, and that fixed port limits the project to one concurrently running worktree unless the surrounding runtime provides its own isolation.

### Multiple Endpoints From One Process

A service represents one listener, not necessarily one process. When one process listens on multiple ports, declare one Chappai service for each listener and pass every assigned port to the existing process launcher. For example, a Jaeger process can receive telemetry privately while exposing its UI:

```yaml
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
```

`${services.jaeger-otlp.target}` resolves to a direct loopback target and does not need a route. Browser users can use `http://${services.jaeger-ui.host}`. To route the collector through Caddy instead, set `jaeger-otlp.expose: true` and use `http://${services.jaeger-otlp.host}`. Chappai allocates and communicates these endpoint identities; it does not start or supervise the process.

Chappai reads `.env` when it exists. For a linked Git worktree with no `.env` yet, it first tries the main worktree's `.env` (or that checkout's configured `environment.output`). If there is no main checkout or source file, it uses the current worktree's `.env.input` when available. It replaces or appends only keys listed under `environment.values`, preserving unrelated assignments, comments, and ordering. For the configuration above, it writes:

```text
API_PORT=3000
API_URL=http://api.feat-live-search.myapp.localhost
```

`output` and `input` are configurable workspace-relative paths. Keep secret-bearing environment files Git-ignored in every worktree. Declare settings that must differ between worktrees under `environment.values` (for example, `SQLITE_PATH: ${workspace.root}/data/dev.sqlite`).

To pick up a rotated key or other changes from the main checkout, run `chappai env --reset-from-main` in a provisioned linked worktree. This **discards local edits and worktree-only keys**, then reapplies the current worktree's managed values. If the main source is missing or cannot be read or merged, the existing output is left alone. Duplicate definitions or multiline values for a managed key are rejected rather than rewritten ambiguously.

## Caddy Integration

Chappai reads Caddy's live JSON configuration through the Admin API. It selects the server already containing `@id: chappai.routes.v1`, or the only suitable HTTP server. Multiple plausible servers require `caddy.server` or `--server`.

Caddy must be started with a configuration containing `apps.http.servers`; see [Set Up Caddy](#set-up-caddy). Chappai reports a blank Caddy configuration as reachable but unconfigured rather than replacing the root configuration.

The scheme and port are inferred from the selected server's listeners. Standard ports are omitted; nonstandard listeners produce URLs such as `http://api.demo.localhost:8080`. Override unusual setups with `caddy.public_origin` or `--public-origin`, which must contain `{host}`.

Only Chappai's tagged route subtree is replaced. Existing manual routes and other servers are preserved. Updates use Caddy ETags and a cross-process Chappai lock. Reloading Caddy from another source can replace Admin API changes; `chappai status` reports drift and `chappai caddy sync` restores desired routes.

Caddy's default Admin endpoint is `http://localhost:2019`. Chappai refuses non-loopback Admin endpoints unless `--allow-remote-admin` is explicitly supplied.

## Security

- Backend targets default to `127.0.0.1`.
- `.localhost` routes require the connecting client to be loopback, even if Caddy listens on a LAN interface.
- SSH forwarding works because forwarded connections arrive at Caddy over loopback.
- Remote aliases omit the loopback restriction and must be explicitly declared.
- The dashboard binds to loopback, validates Host headers, and uses a per-process token for mutations.
- Environment output paths cannot escape the workspace, including through symlinked parent directories.
- Git remote credentials are removed before repository metadata is stored.

Treat routes to development agents such as OpenCode as privileged. Prefer SSH forwarding over remote aliases.

## State

On Linux, registry state defaults to:

```text
$XDG_DATA_HOME/chappai/registry.json
~/.local/share/chappai/registry.json  # when XDG_DATA_HOME is unset
```

On macOS it uses `~/Library/Application Support/chappai/registry.json`.

Registry writes use a separate advisory lock, temporary file, file sync, and atomic rename. Set `CHAPPAI_DATA_DIR` and `CHAPPAI_CONFIG_DIR` to override locations, which is also useful for isolated testing.

## Development

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
```

See [`DEPENDENCIES.md`](DEPENDENCIES.md) for the 14-day dependency quarantine policy, direct-dependency rationale, and audit procedure.

The Caddy fixture in `tests/fixtures/caddy.json` uses isolated ports `22019` and `22080` for manual integration testing.
