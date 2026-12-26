# Chappai for OpenCode

Bring your [Chappai](https://github.com/ryanmeador/chappai) worktree into
[OpenCode](https://opencode.ai/). The **Chappai** tab shows which services are
running, links to services with routes, and lets you start the app from your session.

## Install

Use OpenCode Desktop or Web 2.6.6 or newer. The Web build must support
third-party GUI plugins. Install
[Chappai 0.5.0 or newer](https://github.com/ryanmeador/chappai#install)
on the machine hosting your sessions and put `chappai` on the OpenCode
server’s `PATH`.

On that machine, install the [npm package](https://www.npmjs.com/package/opencode-chappai)
through OpenCode:

```sh
opencode plugin add opencode-chappai
```

If Desktop connects to a remote OpenCode server, install the plugin on both
the remote server and the machine running Desktop so both parts are available.

> **Approval required:** In **Settings → Extensions → Plugins**, approve the
> `server-rpc` capability when OpenCode prompts you. The Chappai tab needs it
> to read and start services.

To pin a version, run `opencode plugin add opencode-chappai@0.1.2`.
The plugin provides `chappai-setup` automatically and keeps any copy OpenCode
already discovers. The skill's `chappai env keys` fallback requires CLI 0.6.0
or newer. If you installed the skill separately, update it by running
`chappai skill install` with the latest CLI.

## Use the Chappai tab

In a session, open **Chappai** from the side panel’s **+** menu or run
**Open Chappai** from the command palette. On narrow screens, look in **More**.

- **Services:** The tab refreshes while visible and shows links first, in
  `chappai.yaml` declaration order. Services listed in the file but missing
  from the registry show **Not provisioned**.
- **Start services:** Runs `chappai up` for the session’s worktree. The plugin
  checks for existing listeners before starting, then waits up to 60 seconds
  for required services to listen and pass their health checks. Optional
  services (`required_for_startup: false`) still show their health.
- **View output:** Shows selectable startup logs that refresh about every five
  seconds while the tab is visible. The copy button copies the latest 16,384
  characters.

Run `opencode plugin check` to check for updates. To uninstall, run
`opencode plugin remove` with the same package spec you used to install it.

## Install from a checkout

To try unpublished changes, run this from `integrations/opencode/` in a
Chappai checkout using Node.js 22.19 or newer:

```sh
npm ci
npm run build
npm run check
```

Add the absolute path to the plugin directory to the `plugins` array in your
global `~/.config/opencode/opencode.json(c)`:

```jsonc
{
  "$schema": "https://opencode.ai/config.json",
  "plugins": ["/path/to/chappai/integrations/opencode"]
}
```

Re-run `npm run build` after editing `skills/chappai-setup/SKILL.md` in the
repository root. `npm pack` builds the packaged skill and license automatically.
