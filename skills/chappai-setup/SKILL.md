---
name: chappai-setup
description: Configure Chappai when a user asks to add, create, update, or troubleshoot chappai.yaml for an application.
---

# Chappai Setup

Use this skill only for configuring Chappai in an application. Chappai assigns stable local ports and hostnames to services in a workspace and manages their Caddy routes. It does not start or supervise services except when `chappai up` runs the project's configured start command.

## Inspect First

Before editing, inspect the project root and its existing development setup:

- Read package scripts, Compose files, process-manager files, and project documentation to identify independently running HTTP services.
- Read existing `.env`, `.env.example`, or equivalent templates to determine which port and URL variables the application consumes. Do not expose secret values.
- Identify a health endpoint only when the application already provides one. Otherwise omit `health` or use `type: tcp`.
- Check whether `chappai` is installed with `chappai --version`.

Ask a short question only when service boundaries, the start command, or which services should be reachable in a browser cannot be inferred from the project.

## Write chappai.yaml

Create or update only the project-root `chappai.yaml`. Chappai configuration is strict: do not add undocumented fields.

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

- Declare every independently started service under `services`. `expose: true` gives the service a `.localhost` route through Caddy; use `false` for workers and private services.
- Do not set `port` unless the application cannot accept a Chappai-assigned port.
- Map only the environment variables the application actually consumes under `environment.values`. Use `${services.<name>.port}` for listener ports and `http://${services.<name>.host}` for routed URLs.
- Keep the application's existing environment file convention. Chappai defaults to merging managed values into `.env`, using `.env.input` only to bootstrap a missing `.env`.
- Set `commands.start` to the existing project development command when one is known. Do not invent a process manager or change scripts merely to use Chappai.
- For directories that are not Git worktrees, add `project.name` and `workspace.name`, or explain that the user must pass `--project` and `--name` when provisioning.

## Verify Safely

After writing the configuration, run:

```sh
chappai workspace provision
```

This validates the configuration, assigns ports, and updates the managed environment values without starting application processes. Use `chappai up` only when the user asks to start the project; it provisions first, then replaces itself with `commands.start`.

If Caddy is unavailable, provisioning still succeeds with a warning. Do not install, start, restart, or modify Caddy without the user's approval because this can require elevated privileges and affects other local projects. When Caddy is ready, run `chappai caddy sync`.

Report the created configuration, generated service URLs, and any action the user still needs to take.
