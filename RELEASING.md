# Releasing Chappai

## Release Prerequisites

- The canonical repository, homepage, and documentation URLs in `Cargo.toml`
  must be current.
- GitHub Private Vulnerability Reporting must be enabled, and the Security tab
  must expose **Report a vulnerability**.
- The maintainer has permission to publish the `chappai` package on crates.io.

## Release Checklist

1. Update `version` in `Cargo.toml` and add a dated version section to
   `CHANGELOG.md`.
2. Run the required checks:

   ```sh
   cargo fmt --check
   cargo test --all-targets
   cargo clippy --all-targets -- -D warnings
   cargo audit
   cargo package
   ```

3. Inspect the generated crate with `cargo package --list` and confirm it
   includes the setup skill and required documentation, but no build output or
   local configuration.
4. Commit the release changes and create an annotated `vX.Y.Z` tag.
5. Push the commit and tag, then verify CI against the tag.
6. Publish the crate:

   ```sh
   cargo publish
   ```

7. Verify installation from a clean environment:

   ```sh
   cargo install chappai --version X.Y.Z
   chappai --version
   chappai skill install
   ```

8. Create a GitHub Release for the tag with the corresponding changelog
   entries. Add checksummed platform binaries when binary releases are
   automated.

## Security Releases

For a confirmed vulnerability, prioritize the fix over the normal dependency
quarantine when necessary, as documented in `DEPENDENCIES.md`. Publish release
notes that describe the impact, affected versions, and upgrade path without
including unnecessary exploit details.
