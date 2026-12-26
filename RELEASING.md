# Releasing Chappai

Chappai ships as the `chappai` CLI on crates.io, CLI binaries on GitHub
Releases, and the `opencode-chappai` plugin on npm. The CLI and plugin are
versioned independently; Git tags use the CLI version.

## Local preparation

1. For a CLI release, update `Cargo.toml`, refresh the root package version in
   `Cargo.lock`, and update `CHANGELOG.md`. For a plugin release, update
   `integrations/opencode/package.json`, its lockfile, and `gui/plugin.toml` to
   the same plugin version. Confirm the documented minimum CLI and OpenCode
   versions still match the plugin.
2. Run the Rust checks from the repository root:

   ```sh
   cargo fmt --check
   cargo test --locked --all-targets
   cargo +1.89 test --locked --all-targets
   cargo clippy --locked --all-targets -- -D warnings
   cargo audit
   cargo package --locked --list
   cargo publish --locked --dry-run
   ```

   Check that the crate includes the lockfile, license, README, dashboard
   assets, and `skills/chappai-setup/SKILL.md`, and excludes local configuration
   and the OpenCode integration. For uncommitted release edits, pass
   `--allow-dirty` to the two package checks and inspect what was packed.
3. In `integrations/opencode/`, using Node.js 22.19 or newer, run:

   ```sh
   npm ci
   npm run check
   npm audit --omit=dev
   npm pack --dry-run
   npm pack
   npm publish --access public --dry-run ./opencode-chappai-X.Y.Z.tgz
   ```

   Install that exact tarball with `npm install /absolute/path/to/opencode-chappai-X.Y.Z.tgz`
   in a scratch project. Point an isolated OpenCode configuration at the installed
   `node_modules/opencode-chappai` directory. Verify that the plugin loads, registers
   `chappai-setup`, and shows its panel after `server-rpc` approval in a supported
   desktop or web client. The tarball should include the server and GUI sources, the
    canonical setup skill, `README.md`, and the root `LICENSE`. The `X.Y.Z`
    here is the **plugin** version.
4. To smoke-test a CLI binary archive locally, install the Rust target for
   your host with `rustup target add TARGET`, then run
   `bash scripts/package-release.sh TARGET target/release-artifacts` from the
   repository root. Use one of the [documented targets](README.md#prebuilt-binary).
   The script builds the CLI with the locked dependencies, runs it, checks
   its embedded skill, and packages the binary, README, and license.

## Maintainer release

1. Verify that **Report a vulnerability** is visible on the repository’s
   **Security** tab; enable Private Vulnerability Reporting in repository
   settings if necessary. Make sure you can publish to both registries.
    Authenticate with `cargo login` as needed. For npm, configure the
    [stage-only trusted publisher](#npm-trusted-publisher) once.
2. Review and commit the release changes, ensure the workflow is on the default
   branch, and create and push an annotated `vX.Y.Z` tag at the release commit
   along with the branch. Wait for CI to pass on the tag.
3. Run the **Release artifacts** workflow from `main` and enter `vX.Y.Z` in
   the **tag** field. With the GitHub CLI, use
   `gh workflow run release-artifacts.yml --ref main -f tag=vX.Y.Z`. The workflow
    checks out the chosen tag, builds and verifies the four Linux and macOS
    archives, then stages a draft GitHub Release with those archives,
    `SHA256SUMS`, and the matching notes from the tagged `CHANGELOG.md`.
4. Open the draft from the workflow summary and verify that it has the correct
    tag, notes, and five attachments. The `chappai-release` workflow artifact
    also contains the files if you want to verify their checksums locally:

   ```sh
   sha256sum -c SHA256SUMS    # Linux
   shasum -a 256 -c SHA256SUMS # macOS
   ```

5. From a clean checkout of the release commit, publish the CLI with
   `cargo publish --locked`.
6. Review the draft on GitHub and click **Publish release**.
7. When releasing the plugin, run **Stage npm package** from `main` with the
    same CLI tag. The workflow checks and packs the plugin, then submits the
    tarball to npm for approval. Review the workflow's audit output and the
    package under **Staged Packages** on npmjs.com, then click **Approve** and
    complete 2FA. For a plugin-only release, skip the CLI tag, binary workflow,
    crates.io publication, and GitHub Release; leave the workflow's **tag**
    field blank to build the selected `main` commit.
8. Verify the published channels from a clean environment: install the CLI
   with `cargo install --locked chappai --version X.Y.Z`, run `chappai --version`,
   and try `chappai --data-dir /path/to/scratch/data skill install --path /path/to/scratch/skills`.
   Verify and install a GitHub binary using the [README](README.md#prebuilt-binary).
   Install the published plugin with `opencode plugin add opencode-chappai@X.Y.Z`
    (using the plugin version) and confirm the setup skill and panel are available.

### npm trusted publisher

In the npm settings for `opencode-chappai`, add a GitHub Actions trusted
publisher for owner `ryanmeador`, repository `chappai`, and workflow filename
`stage-npm.yml`. Leave the environment name blank and leave **Allow npm
publish** and **Allow npm dist-tag** off. Run the workflow and approve its
first staged release within npm's two-day verification window. The workflow
gets a short-lived credential from npm through OIDC; it needs no npm token.

## Security Releases

For a confirmed vulnerability, prioritize the fix over the normal dependency
quarantine when necessary, as documented in `DEPENDENCIES.md`. Publish release
notes that describe the impact, affected versions, and upgrade path without
including unnecessary exploit details.
