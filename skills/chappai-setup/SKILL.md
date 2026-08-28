---
name: chappai-setup
description: Configure Chappai when a user asks to add, create, update, or troubleshoot chappai.yaml for an application.
---

# Chappai Setup

Use this skill only for configuring Chappai in an application. Chappai assigns stable local ports and hostnames to services in a workspace and manages their Caddy routes. It is not a process supervisor or deployment tool. `chappai up` is only a convenience command: it provisions, then replaces itself with the project's configured start command. It does not retain a process to supervise services. Continue using the project's own scripts or process manager to stop, restart, deploy, or otherwise manage services.

## Inspect First

Before editing, inspect the project root and its existing development setup:

- Read package scripts, Compose files, process-manager files, and project documentation to identify independently running HTTP services.
- Read checked-in `.env.example`, `.env.input`, or equivalent templates to determine which port and URL variables the application consumes. Do not expose secret values.
- Identify a health endpoint only when the application already provides one. Otherwise omit `health` or use `type: tcp`.
- Check whether `chappai` is installed with `chappai --version`.
- Run `chappai reference` when determining supported configuration fields or substitutions.
- After provisioning, use `chappai workspace info --json` to inspect resolved service ports, direct targets, and URLs without reading `.env`.
- Read the generated environment output only when checked-in configuration does not establish the application's variable convention or when unmanaged values must be preserved. Do not report secret values. `chappai env` regenerates the managed output; it is not an inspection command.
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

Apply these rules:

- Declare every HTTP-capable endpoint under `services`. A service is an endpoint, not necessarily a process: one process that listens on multiple ports needs one service per port. `expose: true` gives the service a `.localhost` route through Caddy; use `false` for workers and private services.
- Do not set `port` unless the application cannot accept a Chappai-assigned port.
- Map only the environment variables the application actually consumes under `environment.values`. Use `${services.<name>.port}` for listener ports, `${services.<name>.target}` for direct private traffic, and `http://${services.<name>.host}` for routed URLs. `${services.<name>.host}` requires `expose: true`; using it for an unexposed service is an error.
- Keep the application's existing environment file convention. Chappai defaults to merging managed values into `.env`, using `.env.input` only to bootstrap a missing `.env`.
- If the project has no existing environment-file convention, add `.env` to its `.gitignore` without removing existing ignore rules. Do not add it when an existing convention already determines which generated environment files are ignored.
- Set `commands.start` to the existing project development command when one is known. Do not invent a process manager or change scripts merely to use Chappai.
- For directories that are not Git worktrees, add `project.name` and `workspace.name`, or explain that the user must pass `--project` and `--name` when provisioning.

Supported project fields are `project.name`, `workspace.name`, `services`, `environment` (`output`, `input`, and `values`), and `commands.start`. Supported service fields are `expose`, `target_host`, `port`, `hostname`, `remote_aliases`, and `health`. The available substitutions are `${services.<name>.port}`, `${services.<name>.target_host}`, `${services.<name>.target}`, `${services.<name>.host}`, `${workspace.name}`, and `${project.name}`.

## Multiple Endpoints From One Process

When one process listens on multiple HTTP ports, declare an endpoint for each port and pass each assigned value through the application's existing launcher. For example, a Jaeger process can keep OTLP private while exposing its UI:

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

Chappai can register an HTTP service that outlives individual worktrees, such as a locally running OpenCode instance. Shared services are global registrations, not entries in a project's `chappai.yaml`.

When the user asks to expose a persistent local service, or the project explicitly depends on one, confirm its host and port and register it separately:

```sh
chappai service add opencode --port 4096
```

Use `--host` for a non-loopback target, `--no-expose` when it should not receive a hostname route, and `chappai service remove NAME` to unregister it. Do not register persistent services by default, and do not use them for processes that should run independently in every worktree. Chappai registers and routes these services but does not supervise their processes; retain the user's existing launch mechanism.

## Verify Safely

After writing the configuration, run:

```sh
chappai workspace provision
```

This validates the configuration, assigns ports, and updates the managed environment values without starting application processes. Use `chappai up` only when the user asks to start the project; it provisions first, then replaces itself with `commands.start`. Never use `up`, `workspace provision`, or `workspace release` to stop, restart, or deploy services: `workspace release` only unregisters the workspace and removes its routes.

If Caddy is unavailable, provisioning still succeeds with a warning. Do not install, start, restart, or modify Caddy without the user's approval because this can require elevated privileges and affects other local projects. When Caddy is ready, run `chappai caddy sync`.

Report the created configuration, generated service URLs, and any action the user still needs to take.
