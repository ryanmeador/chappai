# Chappai

Chappai is a cross-platform local service registry and Caddy routing manager. It assigns stable ports to project workspaces, renders cross-service environment files, publishes hostname routes through Caddy, and provides a local dashboard.

```text
api.fix-auth.myapp.localhost -> 127.0.0.1:3000
web.fix-auth.myapp.localhost -> 127.0.0.1:3001
```

Chappai does not create Git worktrees, run Caddy, or supervise application processes. It works with manually started processes, Overmind, Docker Compose, package scripts, systemd, and launchd.

## Requirements

- macOS or Linux
- Caddy 2 with its Admin API enabled for hostname routing
- Git only when using Git-aware workspace discovery

## Install

Build from this checkout:

```sh
cargo install --path .
```

## Quick Start

Add `chappai.yaml` to a project:

```yaml
version: 1

services:
  web:
    expose: true
    env:
      API_URL: ${services.api.url}

  api:
    expose: true

  worker:
    expose: false

commands:
  start: overmind start
  stop: overmind quit
```

Provision the current Git worktree:

```sh
chappai workspace provision
```

For an ordinary directory, declare names or pass them on the command line:

```yaml
project:
  name: myapp
workspace:
  name: fix-auth
```

```sh
chappai workspace provision --project myapp --name fix-auth
```

Provisioning writes `.env.chappai`, reserves ports, and attempts an idempotent Caddy sync. If Caddy is stopped, registration succeeds with a warning; run `chappai caddy sync` after starting it. Use `--no-caddy` for intentionally offline mutations.

## Commands

```text
chappai workspace provision [--path PATH] [--project NAME] [--name NAME]
chappai workspace release [--path PATH]
chappai service add NAME [--port PORT] [--host HOST]
chappai service remove NAME
chappai list
chappai status [--json]
chappai cleanup [--yes]
chappai caddy sync
chappai env [--path PATH]
chappai open SERVICE [--print]
chappai dashboard [--port PORT] [--no-open]
chappai command NAME [--path PATH]
```

Shared services are persistent and do not belong to a workspace:

```sh
chappai service add opencode --port 4096
chappai service add qwen --port 8081 --alias qwen.llama.localhost
```

`chappai command start` executes the declared command in the workspace with inherited input and output. Chappai exits with the command and does not restart or monitor it.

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
      path: /health
    env:
      DATABASE_URL: ${services.database.url}
```

Supported substitutions:

```text
${services.<name>.port}
${services.<name>.url}
${services.<name>.host}
${services.<name>.target}
${workspace.name}
${project.name}
```

The generated file also contains namespaced values such as `CHAPPAI_API_PORT`, `CHAPPAI_API_URL`, `CHAPPAI_API_HOST`, and `CHAPPAI_API_TARGET`. Set `env_file` to another relative path inside the workspace if needed.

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
