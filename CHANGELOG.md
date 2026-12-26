# Changelog

All notable changes to Chappai are documented in this file.

This project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Until 1.0, minor releases may include breaking changes.

## 0.6.0 - 2026-12-26

- Added `chappai env keys` to list variable names from a workspace's existing
  environment file or seed without exposing values or changing the file.
- Updated `chappai-setup` to use `chappai env keys` rather than inspect
  environment files directly.
- Released OpenCode plugin 0.1.2 with the updated setup skill.

## 0.5.1 - 2026-12-24

- Clarified installation, Caddy and ports-only setup, and how to use Chappai
  with Git worktrees and shared services.
- Expanded the bundled `chappai-setup` skill to cover starting services,
  including how to name a detached worktree.
- Released OpenCode plugin 0.1.1 with a shorter session hint that directs
  agents to the bundled skill and clearer installation and approval steps.

## 0.5.0 - 2026-12-07

- Added `chappai workspace info --json --health` to check registered services
  in a single worktree.
- Added a workspace `ready` verdict to the scoped health report.
  Services marked `required_for_startup: false` retain their own health status
  without blocking readiness.
- Linked Git worktrees seed their environment files from the main checkout.
  Use `chappai env --reset-from-main` to replace a worktree's environment with
  a fresh copy that reapplies its managed values.
- Added a plugin for OpenCode Desktop 2.6.6 or newer and Web builds with
  third-party GUI plugin support, with worktree service links, health,
  startup verification, selectable startup output, and the bundled `chappai-setup`
  skill.

## 0.3.1 - 2026-09-01

- Fixed provisioning a secondary Git worktree so it retains the existing
  project's name and port block.

## 0.3.0 - 2026-08-28

- Added `chappai reference`, an installed CLI reference for project configuration,
  environment substitutions, and routing rules.
- Added a favicon to the dashboard.
- Expanded the distributed `chappai-setup` skill with self-contained routing,
  environment-inspection, and multi-endpoint process guidance.

## 0.2.0 - 2026-08-21

- Added `workspace info` for secret-free inspection of workspace service
  metadata, including ports, hosts, and URLs.

## 0.1.0

- Initial public release.
- Stable local ports and hostnames for services in Git worktrees.
- Caddy Admin API route synchronization.
- Managed workspace environment files, shared services, status checks, and a
  loopback dashboard.
- Global Agent Skills-compatible `chappai-setup` installer.
- Credential-safe Git remote metadata and symlink-safe skill installation.
