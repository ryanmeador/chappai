# Changelog

All notable changes to Chappai are documented in this file.

This project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Until 1.0, minor releases may include breaking changes.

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
