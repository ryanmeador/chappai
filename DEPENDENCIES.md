# Dependency Policy

Chappai minimizes runtime dependencies and treats `Cargo.lock` as part of the reviewed source.

## Update Policy

- Direct dependencies are pinned exactly in `Cargo.toml`.
- Normal updates use a minimum 14-day quarantine after publication.
- A release may bypass the quarantine only to fix an applicable security advisory.
- Lockfile changes are reviewed for new packages, duplicate versions, build scripts, native code, and unexpected feature activation.
- `cargo audit`, the complete test suite, Clippy, and formatting checks must pass before dependency updates are committed.
- Dependency updates are not merged automatically.

The policy is about reducing exposure to newly published compromises, not avoiding maintained software. An older release is not preferred when it is deprecated, vulnerable, or abandoned.

## Direct Runtime Dependencies

| Crate | Purpose | Selection note |
| --- | --- | --- |
| `anyhow` | CLI error context | `1.0.103` contains the RustSec fix for `RUSTSEC-2026-0190` and predates the quarantine cutoff. |
| `chrono` | Persisted UTC timestamps | Established `0.4` release, older than the quarantine window. |
| `clap` | CLI parsing and help | Pinned to the newest release outside the quarantine window. |
| `directories` | XDG and macOS application paths | Small, platform-specific path adapter; latest stable release. |
| `serde` | Registry/config serialization | Pinned outside the quarantine window. |
| `serde_json` | Registry and Caddy JSON | `1.0.157` fixes `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and `RUSTSEC-2026-0659`. |
| `yaml_serde` | Project/global YAML configuration | Maintained by the YAML organization; replaces deprecated `serde_yaml`. |
| `sha2` | Stable port probing and routing fingerprints | Widely used RustCrypto implementation. |
| `tempfile` | Same-directory atomic file replacement | Avoids custom temporary-file race and cleanup logic. |
| `tiny_http` | Loopback dashboard server | Latest stable release, no default TLS, small graph, no known advisory. Its age is accepted because no newer stable release exists. |
| `ureq` | Caddy Admin API and backend health HTTP | TLS and compression features are disabled; pinned below the current release and outside quarantine. Remote Admin API access is opt-in and uses plaintext HTTP, so loopback is strongly preferred. |
| `uuid` | Persistent registry identities and dashboard tokens | Pinned to the newest release outside the quarantine window. |

Development-only dependencies are `assert_cmd` and `predicates` for CLI integration tests.

## Audit Baseline

On 2026-07-27:

- `cargo audit` scanned 1,170 RustSec advisories and reported no vulnerabilities.
- The normal dependency tree contained 94 entries, reduced from 288.
- `cargo tree --duplicates` reported no duplicate crate versions.
- The normal graph contained no Tokio, Hyper, Rustls, QUIC, ICU, OpenSSL, or native TLS stack.

Run the review locally with:

```sh
cargo tree --edges normal
cargo tree --duplicates
cargo audit
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## OpenCode plugin

The plugin pins `@opencode/plugin` to an exact SDK release. Check the production
dependency tree with `npm audit --omit=dev` from `integrations/opencode/`.

OpenCode SDK 2.6.7 still brings in `tar` 7 through `@opencode/util`'s `pacote`
and `@npmcli/arborist` dependencies. This is a known upstream audit finding for
the plugin's npm release. Follow the
[pacote migration to `tar` 8](https://github.com/npm/pacote/pull/561). When a
compatible OpenCode SDK release picks up the fixes on both paths, update the
SDK pin and verify that a fresh install of the packed plugin no longer
resolves an affected `tar` version.
