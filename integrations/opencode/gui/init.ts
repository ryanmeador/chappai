import plugin from "@opencode/plugin"
import ui from "@opencode/ui"
import type { StartResult, WorkspaceResult } from "../src/rpc.ts"

const panelID = "services"
const cacheLimit = 32
const messages = {
  "missing-cli": "Chappai was not found on the OpenCode server’s PATH.",
  unregistered: "This worktree is not registered yet. Run chappai up to start its services.",
  unconfigured: "This worktree has no chappai.yaml. Use the chappai-setup skill to configure it.",
}
const health = {
  up: { text: "Up", variant: "success" },
  down: { text: "Down", variant: "danger" },
  unknown: { text: "Unknown", variant: "neutral" },
  unprovisioned: { text: "Not provisioned", variant: "neutral" },
} as const

export default plugin.defineWindow((ctx) => {
  const { Layout, Server, Sessions, System } = ctx.services
  const changed = ctx.CreateSignal()
  const workspaces = new Map<string, { result?: WorkspaceResult; loading: boolean; error?: string; fetchedAt: number }>()
  let mobileRendered = false
  let startAction: { key: string; pending: boolean; message?: string } | undefined
  let outputKey: string | undefined

  function key(session: Session) {
    return JSON.stringify([session.serverId, session.directory])
  }

  async function refresh(replacePending = false) {
    const session = Sessions.Routed()
    if (!session) return
    const sessionKey = key(session)
    const cached = workspaces.get(sessionKey)
    if (cached?.loading && !replacePending) return
    const request = {
      result: cached?.result,
      loading: true,
      error: undefined as string | undefined,
      fetchedAt: System.Now(),
    }
    workspaces.delete(sessionKey)
    workspaces.set(sessionKey, request)
    changed.Fire()
    try {
      const response = await Server.RpcAsync("chappai", "workspace", { sessionID: session.id })
      const result = (response.json as { output?: WorkspaceResult } | undefined)?.output
      if (!response.ok || !result) {
        request.error = "Could not read Chappai services. Check that Chappai is enabled on this session’s server."
      } else {
        request.result = result
      }
    } catch {
      request.error = "Could not reach the OpenCode server."
    } finally {
      request.loading = false
      for (const [cachedKey, entry] of workspaces) {
        if (workspaces.size <= cacheLimit) break
        if (!entry.loading) workspaces.delete(cachedKey)
      }
      changed.Fire()
    }
  }

  async function refreshVisible() {
    const state = Layout.PanelState(panelID)
    const sessionKey = keyIfRouted()
    const result = sessionKey ? workspaces.get(sessionKey)?.result : undefined
    // Mobile can show the panel without reporting a visible side-panel tab.
    const verifying = result && "launch" in result && result.launch?.waiting
    if (state === "visible" || state === "selected" || verifying) await refresh()
  }

  async function start(session: Session) {
    const routed = Sessions.Routed()
    if (!routed || routed.id !== session.id || key(routed) !== key(session) || startAction?.pending) return
    const action = { key: key(session), pending: true, message: undefined as string | undefined }
    let started = false
    startAction = action
    changed.Fire()
    try {
      const response = await Server.RpcAsync("chappai", "start", { sessionID: session.id })
      const result = (response.json as { output?: StartResult } | undefined)?.output
      if (response.ok && result) {
        started = result.started
        action.message = started ? undefined : result.message
      }
      else action.message = "Could not start Chappai. Check that the CLI is available on the server."
    } catch {
      action.message = "Could not reach the OpenCode server."
    } finally {
      if (keyIfRouted() === action.key) await refresh(started)
      action.pending = false
      changed.Fire()
    }
  }

  function keyIfRouted() {
    const session = Sessions.Routed()
    return session ? key(session) : undefined
  }

  Sessions.RoutedChanged.Connect(refreshVisible)
  const polling = task.spawn(async () => {
    while (true) {
      // Ask the mobile surface to render again. Only a mounted surface
      // renews this request or schedules a fetch.
      if (mobileRendered) {
        mobileRendered = false
        changed.Fire()
      }
      await refreshVisible()
      await task.wait(5)
    }
  })
  ctx.Disposing.Connect(() => task.cancel(polling))

  ctx.AddCommand({
    id: "open",
    title: "Open Chappai",
    run: () => {
      if (Sessions.Routed()) Layout.OpenPanel(panelID)
    },
  })
  ctx.AddPanel({
    id: panelID,
    title: "Chappai",
    icon: "server",
    mobile: { title: "Chappai", order: 45, kind: "menu", icon: "server" },
    onFocus: () => refresh(),
    render(view, props) {
      const session = Sessions.Routed()
      const sessionKey = session?.id === props.sessionId ? key(session) : ""
      const state = workspaces.get(sessionKey)
      // The mobile More view can render without the side panel ever receiving focus.
      if (props.placement === "mobile" && sessionKey) {
        mobileRendered = true
      }
      if (props.placement === "mobile" && sessionKey && (!state || System.Now() - state.fetchedAt >= 5_000)) {
        task.defer(() => {
          const cached = workspaces.get(sessionKey)
          if (keyIfRouted() === sessionKey && (!cached || System.Now() - cached.fetchedAt >= 5_000)) {
            return refresh()
          }
        })
      }
      const result = state?.result
      const info = result && "info" in result ? result.info : undefined
      const launch = result && "launch" in result ? result.launch : undefined
      const actionMessage = startAction?.key === sessionKey ? startAction.message : undefined
      const cannotConfirmPortsFree = info?.services.some((service) =>
        service.state !== "unprovisioned" && service.listener_state !== "down",
      )
      const launchMessage = launch?.message
      let message = state?.error
      if (!message && !result) message = "Loading services…"
      if (!message && result?.state === "ready" && !info?.services.length) {
        message = "This worktree has no registered services."
      }
      if (!message && result && result.state !== "ready") message = messages[result.state]
      return view.Memo("chappai", `${sessionKey}:${changed.Version()}`, () =>
        ui.col({ w: "full", h: "full", pad: 16, gap: 12, scrollY: true }, [
          ui.row({ w: "full", align: "center", justify: "between", gap: 8 }, [
            ui.col({ grow: 1, minW: 0, gap: 4 }, info ? [
              ...(info.project ? [ui.text(`Project: ${info.project}`, { weight: "semibold", wrap: true })] : []),
              ui.text(`Worktree: ${info.workspace}`, { color: "text-weak", wrap: true }),
            ] : []),
            ui.button({ text: "Refresh", size: "small", disabled: state?.loading, onPress: view.Handler(() => refresh()) }),
          ]),
          ...(message ? [ui.text(message, { color: "text-weak", wrap: true })] : []),
          ...(session && info ? [
            ui.row({ gap: 8, wrap: true }, [
              ui.button({
                text: startAction?.pending && startAction.key === sessionKey ? "Starting…" : "Start services",
                size: "small",
                help: cannotConfirmPortsFree ? "A service is listening, or its port could not be confirmed free." : undefined,
                disabled: !!(cannotConfirmPortsFree || launch?.running || launch?.waiting || startAction?.pending || state?.error),
                onPress: view.Handler(() => start(session)),
              }),
              ...(launch ? [ui.button({
                text: outputKey === sessionKey ? "Hide output" : "View output",
                size: "small",
                onPress: view.Handler(() => {
                  outputKey = outputKey === sessionKey ? undefined : sessionKey
                  changed.Fire()
                }),
              })] : []),
            ]),
            ...(actionMessage || launchMessage ? [ui.text(actionMessage ?? launchMessage ?? "", { color: "text-weak", wrap: true })] : []),
            ...(outputKey === sessionKey && launch ? [
              ui.col({ key: "startup-output", w: "full", gap: 4 }, [
                ui.row({ w: "full", align: "center", justify: "between" }, [
                  ui.text("Startup output", { weight: "semibold" }),
                  ui.iconButton({
                    icon: "copy",
                    size: "small",
                    label: "Copy all captured output",
                    help: "Copy all captured output",
                    disabled: !launch.output,
                    onPress: view.Handler(() => System.CopyText(launch.output)),
                  }),
                ]),
                ui.frame({
                  key: "startup-output-scroll",
                  direction: "col",
                  w: "full",
                  maxH: 240,
                  scrollY: true,
                  stickBottom: true,
                  pad: 8,
                  fill: "surface-1",
                  radius: 6,
                }, [
                  ui.text(launch.output || "No output yet.", { mono: true, selectable: true, wrap: true }),
                ]),
              ]),
            ] : []),
          ] : []),
          ...(info?.services ?? []).map((service) => {
            const url = service.url
            return ui.col({ key: service.name, w: "full", pad: 12, gap: 6, fill: "surface-1", radius: 6 }, [
              ui.row({ align: "center", justify: "between", gap: 8, wrap: true }, [
                ui.text(service.name, { weight: "semibold", wrap: true }),
                ui.badge(health[service.state]),
              ]),
              ...(service.target ? [ui.text(`Target: ${service.target}`, { color: "text-weak", wrap: true })] : []),
              ...(url && /^https?:\/\//i.test(url) ? [
                ui.markdown({ source: `<${url}>`, onLink: view.Handler(() => System.OpenExternal(url)) }),
              ] : []),
            ])
          }),
        ]),
      )
    },
  })
})
