---
name: chappai-setup
description: Use when starting local services with Chappai or configuring or troubleshooting a project's ports, hostnames, routes, or chappai.yaml.
---

# Chappai Setup

Chappai assigns stable local ports and hostnames to services in a workspace and manages their Caddy routes. For separate worktrees to run without port collisions, every host port bound by every workspace-specific process in every project must be declared in Chappai and the assigned value must reach the actual listener. This includes private, non-HTTP, and auxiliary ports.

## Start services

When the user asks to start services in a workspace with `chappai.yaml`, run
`chappai up` from the workspace root. It provisions the workspace and runs
`commands.start`. Use the project's existing tools to stop, restart, or deploy services.

If Git HEAD is detached and `workspace.name` is already set, use that name.
Otherwise, prefer creating an appropriately named branch at the current
commit. Chappai uses the branch name for the workspace by default, and later
commits will land on that branch. If the worktree should stay detached, run
`chappai up --name <name>` with a name unique within the project.

Use `chappai workspace info --json` to find the assigned ports and URLs.

## Inspect First

Before editing, inspect the project root and its existing development setup:

- Read package scripts, Compose files, process-manager files, container port publications, and project documentation to inventory every host listener started for a workspace. Include web and API servers, RPC, metrics, debugging, HMR, telemetry, and other auxiliary ports.
- Determine which port and URL variables the application consumes from its code, launch scripts, documentation, or public example templates that contain only placeholders. If the names are still unclear, run `chappai env keys` from the workspace root. It prints names only and works before provisioning or creating `chappai.yaml`. Treat the names as clues: trace each assigned port through the launcher to the process that binds it.
- Look for hard-coded or default host ports in launch commands and configuration. Ports used only inside an isolated container network do not require Chappai allocation, but every published host port does.
- Identify a health endpoint only when the application already provides one. Otherwise omit `health` or use `type: tcp`.
- Check whether `chappai` is installed with `chappai --version`.
- Run `chappai reference` when determining supported configuration fields or substitutions.
- After provisioning, use `chappai workspace info --json` to inspect resolved service ports, direct targets, and URLs.
- Do not open, print, source, or filter actual environment files, including `.env`, `.env.input`, or a custom `environment.input` or `environment.output`. If `chappai env keys` is unavailable or does not establish a mapping, report the unresolved listener. Chappai preserves unmanaged entries when it merges managed values. Plain `chappai env` regenerates the managed output.
- Do not search Chappai source checkouts, package caches, installed README files, or arbitrary local directories for configuration semantics.

Ask a short question only when service boundaries, the start command, or which services should be reachable in a browser cannot be inferred from the project.

## Write chappai.yaml

Create or update only the project-root `chappai.yaml`. When bootstrapping a project with no environment-file convention, also ensure Chappai's generated `.env` is ignored by version control. Chappai configuration is strict: do not add undocumented fields.

```yaml
services:
  web:
    expose: true

  api:
    expose: true
    health:
      type: http
      path: /health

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

Apply these rules:

- Declare every workspace-specific host listener under `services`, whether public, private, HTTP, or non-HTTP. A service is one listener, not necessarily one process: one process that listens on multiple ports needs one service per port. `expose: true` gives an HTTP service a `.localhost` route through Caddy; `expose: false` still allocates and manages its port but does not route it.
- Do not set `port` unless the application cannot accept a Chappai-assigned port. A fixed port limits concurrent worktrees unless another layer isolates it.
- Map every listener's assigned port through an environment variable the launcher actually consumes. Use `${services.<name>.port}` for listener ports, `${services.<name>.target}` for direct private traffic, and `http://${services.<name>.host}` for routed URLs. `${services.<name>.host}` requires `expose: true`; using it for an unexposed service is an error. Do not leave a listener on an unmanaged default or hard-coded host port.
- Keep the application's existing environment file convention. Chappai defaults to merging managed values into `.env`. For a missing output in a linked Git worktree it seeds from the main worktree's environment output, falling back to `.env.input`. Keep secret-bearing outputs Git-ignored and declare values that must differ across worktrees under `environment.values`.
- If the project has no existing environment-file convention, add `.env` to its `.gitignore` without removing existing ignore rules. Do not add it when an existing convention already determines which generated environment files are ignored.
- Set `commands.start` to the existing project development command when one is known. Do not invent a process manager or change scripts merely to use Chappai.
- For directories that are not Git worktrees, add `project.name` and `workspace.name`, or explain that the user must pass `--project` and `--name` when provisioning.

Supported project fields are `project.name`, `workspace.name`, `services`, `environment` (`output`, `input`, and `values`), and `commands.start`. Supported service fields are `expose`, `target_host`, `port`, `hostname`, `remote_aliases`, `health`, and `required_for_startup`. Set `required_for_startup: false` for opt-in services that should not block startup readiness. The available substitutions are `${services.<name>.port}`, `${services.<name>.target_host}`, `${services.<name>.target}`, `${services.<name>.host}`, `${workspace.name}`, and `${project.name}`.

## Multiple Endpoints From One Process

When one process listens on multiple ports, declare a service for each listener and pass every assigned value through the application's existing launcher. For example, a Jaeger process can keep OTLP private while exposing its UI:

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

Application code sends telemetry directly to `jaeger-otlp` through its loopback target. Browser users reach the UI through `http://${services.jaeger-ui.host}`. If the collector must be routed through Caddy, set `jaeger-otlp.expose: true` and use `http://${services.jaeger-otlp.host}` instead. Chappai does not start or supervise the process.

## Persistent Shared Services

Chappai can register a service that outlives individual worktrees, such as a locally running OpenCode instance. Shared services are global registrations, not entries in a project's `chappai.yaml`.

When the user asks to expose a persistent local service, or the project explicitly depends on one, confirm its host and port and register it separately:

```sh
chappai service add opencode --port 4096
```

Use `--host` for a non-loopback target, `--no-expose` when it should not receive a hostname route, and `chappai service remove NAME` to unregister it. Do not register persistent services by default, and do not use them for processes that should run independently in every worktree; those listeners belong in the project's `chappai.yaml` so each worktree gets distinct ports. Chappai registers and routes these services but does not supervise their processes; retain the user's existing launch mechanism.

## Verify Safely

After writing the configuration, run:

```sh
chappai workspace provision
```

This validates the configuration, assigns ports, and updates the managed
environment without starting application processes. `chappai workspace release`
only unregisters the workspace and removes its routes.

Before reporting completion, compare the service inventory with package scripts, Compose publications, process-manager configuration, and public example templates. Confirm that every workspace-specific host listener has one service entry and that its launch path consumes the corresponding Chappai value. Report any non-configurable or still-unmanaged port as a blocker to collision-free parallel worktrees.

If Caddy is unavailable, provisioning still succeeds with a warning. Do not install, start, restart, or modify Caddy without the user's approval because this can require elevated privileges and affects other local projects. When Caddy is ready, run `chappai caddy sync`.

Report the created configuration, generated service URLs, and any action the user still needs to take.
