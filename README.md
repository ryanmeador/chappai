# Chappai

Chappai gives each local development environment its own stable ports and memorable hostnames. It is designed for parallel coding-agent workflows, where every task may run in a separate Git worktree with its own copy of the application.

Provision a worktree and Chappai allocates its ports, generates its environment file, and adds its routes to Caddy:

```text
api.feat-live-search.myapp.localhost -> 127.0.0.1:3000
web.feat-live-search.myapp.localhost -> 127.0.0.1:3001
```

Chappai manages the network identity and configuration of your services, not their processes. Keep starting them with whatever already fits your project: a package script, Docker Compose, Overmind, systemd, launchd, or a terminal command.

## Requirements

- macOS or Linux
- Caddy 2 with its Admin API enabled for hostname routing
- Optional: Git for automatic worktree discovery and naming

## Install

Build from this checkout:

```sh
cargo install --path .
```

## Quick Start

### 1. Describe the services

Add `chappai.yaml` at the root of your project:

```yaml
version: 2

services:
  web:
    expose: true

  api:
    expose: true

  worker:
    expose: false

environment:
  values:
    WEB_PORT: ${services.web.port}
    API_PORT: ${services.api.port}
    API_URL: http://${services.api.host}

commands:
  start: ./bin/dev
```

Services with `expose: true` receive a local hostname and Caddy route. Every service receives a port and can be referenced by `environment.values`.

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

`up` provisions the workspace, updates `.env`, syncs its Caddy routes, and then replaces Chappai with `commands.start`. The start script remains responsible for loading `.env` in the way the project expects.

If Caddy is not running yet, startup continues with a warning. Routes can be synced later:

```sh
chappai caddy sync
```

To prepare a workspace without starting it, use the lower-level command:

```sh
chappai workspace provision
```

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

### Upgrading version 1 configuration

Configuration version 2 introduced the `.env` merge workflow and `chappai up`. Move per-service `env` entries into `environment.values`, replace `env_file` with `environment.output`, and replace `chappai command start` with `chappai up`. Remove `commands.stop` and any other named commands because only `commands.start` is supported. Automatic `CHAPPAI_<SERVICE>_*` variables are no longer generated; add any values you still need explicitly under `environment.values`. Version 1 files are rejected with an explicit unsupported-version error.

## Glossary

- **Project:** a logical application such as `myapp`. A project owns one port block and can contain several workspaces.
- **Workspace:** one independently runnable copy of a project. Usually this is a Git worktree named from its branch, such as `feat-live-search`; it can also be an ordinary directory with an explicit name.
- **Service:** one HTTP-capable process endpoint within a workspace or shared globally, such as `api`, `web`, or `opencode`. A service has a target host and port, plus zero or more hostname aliases.
- **Shared service:** a service not attached to a workspace, intended to outlive short-lived worktrees, such as a local OpenCode instance.

## Commands

```text
chappai up [--path PATH] [--project NAME] [--name NAME] [--no-caddy]
chappai workspace provision [--path PATH] [--project NAME] [--name NAME] [--no-caddy]
chappai workspace release [--path PATH]
chappai service add NAME [--port PORT] [--host HOST]
chappai service remove NAME
chappai list
chappai status [--json]
chappai cleanup [--yes]
chappai caddy sync
chappai env [--path PATH]
chappai open SERVICE [--print]
chappai dashboard [--port PORT] [--no-open] [--no-caddy]
```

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

If the service does not expose a health endpoint, use `type: tcp` or omit `health`; both treat a successful TCP connection as up.

Environment substitutions are declared only in `chappai.yaml`. The available values for an API service in workspace `feat-live-search` of project `myapp` are:

```text
${services.api.port}    -> 3000
${services.api.host}    -> api.feat-live-search.myapp.localhost
${services.api.target_host} -> 127.0.0.1
${services.api.target}  -> 127.0.0.1:3000
${workspace.name}       -> feat-live-search
${project.name}         -> myapp
```

`port`, `target_host`, and `target` exist for every service. `host` is the routed hostname and optional nonstandard Caddy port; using it for a service without a route is an error. The URL scheme remains explicit in your mapping, as in `http://${services.api.host}`.

Chappai reads `.env` when it exists. Otherwise, it starts from `.env.input` when available. It replaces or appends only keys listed under `environment.values`, preserving unrelated assignments, comments, and ordering. For the configuration above, it writes:

```text
API_PORT=3000
API_URL=http://api.feat-live-search.myapp.localhost
```

`output` and `input` are configurable workspace-relative paths. The input file is used only to bootstrap a missing output file; after that, the output is the source for subsequent updates. Duplicate definitions or multiline values for a managed key are rejected rather than rewritten ambiguously.

## Caddy Integration

Chappai reads Caddy's live JSON configuration through the Admin API. It selects the server already containing `@id: chappai.routes.v1`, or the only suitable HTTP server. Multiple plausible servers require `caddy.server` or `--server`.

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
