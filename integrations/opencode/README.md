# Chappai for OpenCode

This plugin adds a **Chappai** tab to local OpenCode Desktop sessions. Open it
from the side panel’s **+** menu or run **Open Chappai** from the command palette.
It shows the project and worktree, then the services, health, and browser links
where routes exist. Linked services come first, in `chappai.yaml` declaration
order. Put your main browser entrypoint first among the linked services to show
it at the top. The tab refreshes while visible. Services declared but not yet
registered show **Not provisioned**. Chappai versions without
`workspace info --json --health` show **Unknown** for registered services.
In OpenCode Web builds with GUI plugin support, the tab is also available for
sessions on the server hosting the web app. On narrow screens, look for
**Chappai** in the **More** menu.

**Start services** runs `chappai up` on the OpenCode server for the current
worktree. Verified startup requires Chappai 0.5.0 or newer. The panel checks
for existing listeners before starting and offers **View output**
for selectable, scrollable startup logs. The copy icon copies all retained
output (the latest 16,384 characters). After launch, the plugin waits up to
60 seconds for required services to listen and pass their health checks.
Services with `required_for_startup: false` still display their health.
A successful launcher exit alone does not mark services ready.
A detached Git worktree needs an explicit
`workspace.name` in `chappai.yaml`; otherwise name its branch or start manually with
`chappai up --name <name>`.

The plugin also makes the `chappai-setup` skill available and tells the agent to
use `chappai up` when asked to start services in a worktree with `chappai.yaml`.
No separate `chappai skill install` step is needed. If OpenCode already
discovers a copy of `chappai-setup`, the plugin leaves that copy in place.

## Install

Use OpenCode Desktop 2.6.6 or newer, or a Web build with third-party GUI
plugin support. Install [Chappai 0.5.0 or newer](https://github.com/ryanmeador/chappai#install)
on the OpenCode server and make sure `chappai` is on that server’s `PATH`.

Add the [npm package](https://www.npmjs.com/package/opencode-chappai) to the
`plugins` array in `~/.config/opencode/opencode.json(c)`, preserving any
existing entries:

```jsonc
{
  "$schema": "https://opencode.ai/config.json",
  "plugins": ["opencode-chappai"]
}
```

You can also run `opencode plugin add opencode-chappai` on that server. Use a
version such as `opencode-chappai@0.1.0` to pin it. Approve the plugin’s
`server-rpc` capability in **Settings → Extensions → Plugins** when prompted.
For Web, configure the plugin on the server hosting the sessions.

To check for an update, run `opencode plugin check`. To remove the plugin, delete
its entry from `plugins` or run `opencode plugin remove` with the configured
package name (including the version if pinned).

## Install from a checkout

Use this path for development or to try a version that isn't published yet.
Building the local package requires Node.js 22.19 or newer.

From `integrations/opencode/` in this repo:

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

Run `npm run build` after editing the canonical skill at
`skills/chappai-setup/SKILL.md` to refresh its packaged copy. `npm pack` and
`npm publish` from the checkout stage the skill and license via `prepack`.
