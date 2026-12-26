# Chappai

Run the same app in several Git worktrees and you’ll hit port conflicts or
lose track of which URL belongs to which branch. Chappai assigns stable ports,
writes a per-worktree `.env`, and gives services memorable local URLs. Instead
of remembering `localhost:32943`, open `http://api.main.myapp.localhost`.

Run `chappai dashboard` to see links and service health for all your worktrees
in one place.

Keep your existing start command. Configure your app or start script to read
the ports and URLs from the `.env` Chappai generates. If your app expects a
different filename, set `environment.output` in `chappai.yaml`.

## Requirements

- macOS or Linux
- [Caddy 2](https://caddyserver.com/) for friendly hostnames
- Git is optional; Chappai uses it to discover and name worktrees.

## Install

Cargo is the simplest option. You can also install a [prebuilt binary](#prebuilt-binary)
or [build from source](#from-source).

### With Cargo

Install from [crates.io](https://crates.io/crates/chappai) with Rust 1.89 or newer:

```sh
cargo install --locked chappai
```

Run the same command to update, or `cargo uninstall chappai` to remove it.

**For friendly hostnames, [set up Caddy](#set-up-caddy) before running your first worktree.**

### Prebuilt binary

On [the releases page](https://github.com/ryanmeador/chappai/releases/latest),
choose the `.tar.gz` for your platform under **Assets**.

| Platform | Target in the archive name |
| --- | --- |
| macOS 11+ on Apple Silicon | `aarch64-apple-darwin` |
| macOS 11+ on Intel | `x86_64-apple-darwin` |
| Linux on ARM64 | `aarch64-unknown-linux-musl` |
| Linux on x86-64 | `x86_64-unknown-linux-musl` |

Extract the archive and open a terminal in the folder containing `chappai`:

```sh
mkdir -p "$HOME/.local/bin"
install -m 755 chappai "$HOME/.local/bin/chappai"
"$HOME/.local/bin/chappai" --version
```

Add `~/.local/bin` to your `PATH` if it isn't already there. To update, repeat
with the new archive; to uninstall, remove `~/.local/bin/chappai`.
The macOS archives are not notarized. If macOS blocks the downloaded binary,
use the [Cargo installation](#with-cargo).

<details>
<summary>Verify the download before extracting</summary>

Download `SHA256SUMS` from the same release. In the download directory, set
`archive` to the filename you downloaded and run the command for your OS.
Continue only if it reports `OK`.

```sh
archive=chappai-X.Y.Z-x86_64-unknown-linux-musl.tar.gz
# On Linux:
awk -v file="$archive" '$2 == file' SHA256SUMS | sha256sum -c -
# On macOS:
awk -v file="$archive" '$2 == file' SHA256SUMS | shasum -a 256 -c -
```

</details>

### From source

With Rust 1.89 or newer, run this from the repository root:

```sh
cargo install --locked --path .
```

## Set up Caddy

**Caddy is required for friendly hostnames.** Without it, Chappai still
allocates ports, writes `.env`, and runs your start command. See
[Using Chappai without Caddy](#using-chappai-without-caddy) for a ports-only setup.

First install Caddy: use `brew install caddy` on macOS or follow
[Caddy’s package instructions](https://caddyserver.com/docs/install) for your
Linux distribution.

For a new installation, create a `Caddyfile` with just this line:

```caddyfile
:80
```

That’s it! This tells Caddy to listen for HTTP on port 80. Chappai adds its own
routes and leaves existing routes alone.

### macOS with Homebrew

Save the configuration in `$(brew --prefix)/etc/Caddyfile`, then validate it
and start Caddy:

```sh
caddy validate --config "$(brew --prefix)/etc/Caddyfile"
brew services start caddy
```

If Caddy is already running, use `brew services restart caddy`. Check its
status with `brew services info caddy` or see `$(brew --prefix)/var/log/caddy.log`
if it fails to start.

### Linux with systemd

Save the configuration in `/etc/caddy/Caddyfile`, then validate it and start
`caddy.service`:

```sh
sudo caddy validate --config /etc/caddy/Caddyfile
sudo systemctl enable --now caddy
```

If Caddy is already running, use `sudo systemctl restart caddy`. Check its
status with `systemctl status caddy` or its logs with `journalctl -u caddy`.

Without the systemd service, use `:8080` and run
`caddy run --config /path/to/Caddyfile`. Chappai will include `:8080` in URLs
generated after syncing. Bare `caddy run` without a Caddyfile starts the Admin
API but leaves no HTTP server for Chappai to route to.

## Configure and run a project

### 1. Describe the services

In a Git checkout named `myapp`, add this `chappai.yaml` at the root:

```yaml
services:
  web:
    expose: true
  api:
    expose: true
  metrics: {}

environment:
  values:
    WEB_PORT: ${services.web.port}
    API_PORT: ${services.api.port}
    API_URL: http://${services.api.host}
    METRICS_PORT: ${services.metrics.port}

commands:
  start: ./bin/dev
```

Declare one service for every port each worktree binds on the host, including
private ports for metrics, RPC, debugging, or HMR. `expose: true` adds a Caddy
hostname. Without it, Chappai assigns a port without creating a route.

### 2. Provision and start a worktree

Each worktree is its own workspace. From any worktree for the project, run:

```sh
chappai up
```

For example, a worktree on branch `feat/live-search` gets these URLs:

```text
http://web.feat-live-search.myapp.localhost
http://api.feat-live-search.myapp.localhost
```

`chappai up` allocates ports, updates `.env`, syncs Caddy routes, and runs
`commands.start`. Use your project’s usual tools to stop or restart the app.

**After editing `chappai.yaml`, run `chappai workspace provision` again** to
apply changes without starting the app. Restart running services as needed
so they pick up changes to `.env`.

If Caddy is down, startup continues with a warning. Run `chappai caddy sync`
once it’s back. To remove a workspace’s registration and routes, use
`chappai workspace release`; stop its processes separately.

### 3. Inspect or open services

- `chappai status` shows which services are reachable and whether Caddy’s
  routes match Chappai’s configuration.
- `chappai open web` opens the `web` service’s URL in your browser. If several
  worktrees have a `web` service, use `chappai open web.feat-live-search.myapp`.
- `chappai dashboard` opens a browser view of registered worktrees, service
  health, and links.

### Directories without Git

Without Git, Chappai uses the directory name as the project and `default` as
the workspace. To choose names, set them in `chappai.yaml`:

```yaml
project:
  name: myapp
workspace:
  name: local-demo
```

Or pass `--project myapp --name local-demo` to `chappai up` or
`chappai workspace provision`.

## Using Chappai without Caddy

Run `chappai up --no-caddy` to allocate ports, write `.env`, and start the app
without syncing routes. Use `chappai workspace provision --no-caddy` to skip
starting the app as well.

Connect to the assigned host and port directly. Leave out `expose: true` and
use `${services.api.target}` for the address in `environment.values`, for example
`API_URL: http://${services.api.target}`.

## Shared services

A shared service runs once for all worktrees. `chappai service add` gives it
a Caddy hostname without editing the Caddyfile and shows its health and link
on the dashboard. It also reserves the port so Chappai won’t assign it to a
worktree. For an OpenCode server already listening on port 49374:

```sh
chappai service add opencode --port 49374
```

With the default Caddy setup, this creates `http://opencode.localhost`.
Shared registrations survive worktree removal. Use `chappai service remove opencode`
to unregister the service.

`chappai dashboard` registers the dashboard as a shared service automatically.
With the default Caddy setup it’s at `http://chappai.localhost`; without Caddy,
use the `127.0.0.1` URL the command prints.

## Optional: agent integrations

If you use [OpenCode](https://opencode.ai/), the optional
[Chappai plugin](https://github.com/ryanmeador/chappai/tree/main/integrations/opencode#install)
adds service links, health, and the setup skill to Desktop 2.6.6 or newer and
Web builds with third-party GUI plugin support.

If you skip the plugin or use another Agent Skills-compatible harness, install
the setup skill separately:

```sh
chappai skill install
```

The skill goes in `~/.agents/skills/chappai-setup`. Use `--path DIR` for a
different skills directory or `--force` to replace a locally modified copy.
To uninstall the skill, remove its directory.

## Reference

Use this section to look up commands, configuration options, and how Chappai
handles ports, environment files, and routes.

### Commands

```text
chappai up [--path PATH] [--project NAME] [--name NAME] [--no-caddy]
chappai workspace provision [--path PATH] [--project NAME] [--name NAME] [--no-caddy]
chappai workspace info [--path PATH] [--json [--health [--required-only] | --listeners-only]]
chappai workspace release [--path PATH] [--no-caddy]
chappai service add NAME [--port PORT] [--host HOST] [--alias HOSTNAME]
chappai service remove NAME [--no-caddy]
chappai list
chappai status [--json]
chappai cleanup [--yes]
chappai caddy sync
chappai reference
chappai env [--path PATH] [--reset-from-main]
chappai env keys [--path PATH]
chappai open SERVICE [--print]
chappai dashboard [--port PORT] [--no-open] [--no-caddy]
chappai skill install [--path DIR] [--force]
```

`chappai workspace info --json` reports ports and URLs without reading `.env`.
Add `--health` for health, listener status, and workspace readiness;
`--required-only` limits those checks to required services. Use
`--json --listeners-only` for TCP listener checks alone.

`chappai reference` prints the configuration schema, substitutions, and routing
rules. It works without a project, source checkout, or Caddy.

### Persistent dashboard

Run the dashboard in the foreground under launchd, systemd, or another process
manager. Use `--no-open` to avoid launching a browser and `--port` to pin its port:

```sh
chappai dashboard --no-open --port 3999
```

Each Chappai data directory supports one running dashboard. Calling
`chappai dashboard` again opens the existing instance, or prints its URL with
`--no-open`. To change its port, stop it first. The page refreshes its data
every five seconds.

### Port layout

The default hierarchy is:

```text
project 0:      3000-3099
  workspace 0: 3000-3009
  workspace 1: 3010-3019
project 1:      3100-3199
```

Each project gets a block of ports, divided among its workspaces. Assignments
persist when other registrations are removed. If a block fills up or a port
is occupied, Chappai assigns a port from the fallback range.

For containers, declare every port published to the host. Ports used only
inside an isolated container network don’t need host allocations.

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

### Project configuration

Service fields:

```yaml
services:
  api:
    expose: true
    # port: 3000
    # hostname: api.custom.localhost
    # remote_aliases: [api.example.ts.net]
    health:
      type: http
      path: /ready

  web:
    expose: true

environment:
  values:
    API_PORT: ${services.api.port}
    API_URL: http://${services.api.host}
```

Set `health.type: http` and `health.path` to check an endpoint your app serves.
A `2xx` or `3xx` response counts as up. With `type: tcp` or no `health` block,
a successful TCP connection counts as up.

Set `required_for_startup: false` for optional services. They still get health
checks, but won’t prevent `workspace info --json --health` from reporting the
workspace ready. `chappai up` runs your launcher without waiting for readiness.

Use `port: 3000` only when a service or integration requires that exact host
port, such as a registered OAuth callback. Only one worktree can use that port
at a time. Leave `port` unset for parallel worktrees: Chappai assigns each one
a port that stays stable across restarts.

#### Environment files

Declare substitutions in `chappai.yaml` under `environment.values`. For an API
service in the `feat-live-search` workspace of `myapp`, examples include:

```text
${services.api.port}    -> 3000
${services.api.host}    -> api.feat-live-search.myapp.localhost
${services.api.target_host} -> 127.0.0.1
${services.api.target}  -> 127.0.0.1:3000
${workspace.name}       -> feat-live-search
${workspace.root}       -> /home/dev/worktrees/feat-live-search
${project.name}         -> myapp
```

`port`, `target_host`, and `target` work for every service. `host` needs a
configured route and includes the Caddy port if it’s nonstandard. Add the URL
scheme yourself, as in `http://${services.api.host}`.

Chappai updates only the keys in `environment.values`, preserving other
entries and comments. If a linked worktree has no `.env` yet, Chappai seeds it
from the main checkout’s `.env` (or its configured `environment.output`), then
falls back to the worktree’s `.env.input` if the main file is missing.

Use `environment.output` and `environment.input` to change these workspace-relative
paths. Keep files with secrets out of Git and declare any settings that must
differ across worktrees, such as `SQLITE_PATH: ${workspace.root}/data/dev.sqlite`.

Run `chappai env keys` to list variable names, sorted and deduplicated, without
printing values or changing files. It reads the existing output or the seed
source described above. It does not require provisioning or a `chappai.yaml`;
without one, it uses the default paths. If the source contains unsupported or
malformed dotenv syntax, the command fails without printing any names.

To pick up changes from the main checkout, run `chappai env --reset-from-main`
in a provisioned linked worktree. This **discards local edits and worktree-only
keys** before reapplying the workspace’s managed values. If the main file is
missing or the merge fails, the existing file stays intact. Chappai rejects
duplicate definitions or multiline values for managed keys.

#### Multiple endpoints from one process

Declare one service per listener, even when they share a process. For example,
[Jaeger](https://www.jaegertracing.io/) can receive telemetry directly and expose
its UI through Caddy:

```yaml
services:
  jaeger-otlp: {}
  jaeger-ui:
    expose: true

environment:
  values:
    OTEL_EXPORTER_OTLP_ENDPOINT: http://${services.jaeger-otlp.target}
    JAEGER_OTLP_HTTP_PORT: ${services.jaeger-otlp.port}
    JAEGER_UI_PORT: ${services.jaeger-ui.port}
```

Configure the launcher to bind both assigned ports. Send telemetry to
`http://${services.jaeger-otlp.target}` and open
`http://${services.jaeger-ui.host}` in a browser.

### Caddy integration

Chappai uses the Admin API to find the HTTP server that owns `chappai.routes.v1`
or the only suitable HTTP server. If several servers match, choose one with
`caddy.server` or `chappai caddy sync --server NAME`.

An empty Caddy configuration is reachable but has no HTTP server to update;
see [Set up Caddy](#set-up-caddy).

Chappai infers the scheme and port from Caddy’s listeners. Nonstandard ports
appear in URLs such as `http://api.demo.localhost:8080`. To override this,
set `caddy.public_origin` or pass `--public-origin` with a `{host}` placeholder.

Chappai updates only its own routes. Reloading Caddy can remove those routes;
`chappai status` reports the mismatch and `chappai caddy sync` restores them.

Caddy’s default Admin endpoint is `http://localhost:2019`. Chappai requires
`--allow-remote-admin` to use a non-loopback Admin endpoint.

### Security

- Service backends default to `127.0.0.1`. Caddy serves `.localhost` routes
  only to connections from the same machine, even when it listens on the LAN.
  SSH port forwarding lets you reach those routes from another machine:
  Caddy sees the forwarded connection as local.
- Explicit `remote_aliases` don’t have the same-machine restriction.
- The dashboard listens on `127.0.0.1`, accepts only expected hostnames, and
  requires a token for requests that change state.
- Chappai won’t write `.env` outside its workspace, even through a symlink.
- Chappai uses Git’s `remote.origin.url` to group workspaces for the same
  project. If an HTTPS clone URL includes a username or token, Chappai strips
  it before saving the URL in the local [registry](#state).

### State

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
