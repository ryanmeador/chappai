import { Plugin, Skill } from "@opencode/plugin"
import { Schema } from "effect"
import { execFile, spawn } from "node:child_process"
import { readFile, realpath, stat } from "node:fs/promises"
import { basename, join } from "node:path"
import { fileURLToPath } from "node:url"
import { setTimeout as delay } from "node:timers/promises"
import { promisify, stripVTControlCharacters } from "node:util"
import { isMap, isScalar, parse, parseDocument, type Document } from "yaml"
import { Chappai, registeredWorkspace, type StartResult, type WorkspaceResult, type WorkspaceView } from "./rpc.ts"

const run = promisify(execFile)
const decodeWorkspace = Schema.decodeUnknownSync(registeredWorkspace)
const skillFile = new URL("../dist/skills/chappai-setup/SKILL.md", import.meta.url)

type Launch = { running: boolean; waiting: boolean; message: string; output: string; retryAfter?: number }
const startupTimeout = 60_000
const launches = new Map<string, Launch>()
const pending = new Set<string>()

async function loadSkill() {
  const markdown = await readFile(skillFile, "utf8")
  const frontmatter = /^---\r?\n([\s\S]*?)\r?\n---\r?\n/.exec(markdown)
  if (!frontmatter) throw new Error("Missing front matter in the bundled Chappai skill")

  const metadata = parse(frontmatter[1])
  if (typeof metadata?.name !== "string" || typeof metadata?.description !== "string") {
    throw new Error("Invalid name or description in the bundled Chappai skill")
  }
  return {
    id: Skill.ID.make(metadata.name),
    name: Skill.Name.make(metadata.name),
    description: metadata.description,
    path: Skill.Info.fields.path.make(fileURLToPath(skillFile)),
    content: markdown.slice(frontmatter[0].length).trim(),
  }
}

async function worktreeRoot(directory: string, signal?: AbortSignal) {
  // Like Chappai, use the Git worktree root, or the directory itself outside Git.
  const git = await run("git", ["-C", directory, "rev-parse", "--show-toplevel"], {
    signal,
    timeout: 2_000,
  }).catch(() => undefined)
  return git?.stdout.trimEnd() || directory
}

async function readConfig(root: string, signal: AbortSignal) {
  const yaml = await readFile(join(root, "chappai.yaml"), { encoding: "utf8", signal }).catch(() => undefined)
  return yaml === undefined ? undefined : parseDocument(yaml)
}

function orderServices(
  config: Document | undefined,
  registered: typeof registeredWorkspace.Type.services = [],
): WorkspaceView["services"] {
  const services = new Map<string, WorkspaceView["services"][number]>()
  const declared = config?.errors.length === 0 ? config.get("services", true) : undefined
  if (isMap(declared)) {
    for (const { key } of declared.items) {
      if (isScalar(key) && typeof key.value === "string") {
        // Match the CLI's ASCII hostname slug without changing declaration order.
        const name = key.value.replace(/[^A-Za-z0-9]+/g, "-").replace(/^-|-$/g, "").toLowerCase()
        if (name) services.set(name, { name, state: "unprovisioned", target: null, url: null })
      }
    }
  }
  for (const service of registered) {
    services.set(service.name, { ...service, state: service.state ?? "unknown" })
  }
  return Array.from(services.values()).sort((left, right) => Number(!left.url) - Number(!right.url))
}

function configName(config: Document, section: string) {
  const name = config.getIn([section, "name"])
  return typeof name === "string" ? name : null
}

async function inspectWorkspace(root: string, signal: AbortSignal, mode: "display" | "readiness" | "listeners" = "display") {
  const args = ["workspace", "info", "--path", root, "--json"]
  const options = { cwd: root, signal, timeout: 20_000 }
  const flags = mode === "listeners" ? ["--listeners-only"]
    : mode === "readiness" ? ["--health", "--required-only"] : ["--health"]
  const { stdout } = await run("chappai", [...args, ...flags], options).catch((error) => {
    // Older Chappai versions still provide service links, but no scoped health.
    if (mode === "display" && error.stderr?.includes("unexpected argument '--health'")) return run("chappai", args, options)
    throw error
  })
  return decodeWorkspace(JSON.parse(stdout))
}

function isUnregistered(error: unknown) {
  return (error as { stderr?: string }).stderr?.trim() === "error: workspace is not registered"
}

async function waitForReadiness(root: string, launch: Launch, signal: AbortSignal) {
  let services: typeof registeredWorkspace.Type.services | undefined
  try {
    while (!signal.aborted) {
      const workspace = await inspectWorkspace(root, signal, "readiness").catch(() => undefined)
      if (!launch.waiting || signal.aborted) return
      if (workspace) {
        services = workspace.services
        if (workspace.ready) {
          launch.message = "Ready — all required services passed their health checks."
          return
        }
      }
      await delay(2_000, undefined, { signal })
    }
  } catch {
    // A deadline or launcher failure can interrupt the delay.
  } finally {
    if (launch.waiting) {
      launch.waiting = false
      if (signal.aborted) {
        const detail = !services?.length
          ? "Chappai could not verify the workspace’s services."
          : services.every((service) => service.listener_state === "down")
            ? "None of the assigned ports became reachable."
            : "Not all required services passed their health checks."
        launch.message = `Startup verification timed out after 60 seconds. ${detail} Check the startup output and your project’s launcher or port forwarding before retrying.`
      }
    }
  }
}

async function startWorkspace(directory: string, signal: AbortSignal): Promise<StartResult> {
  const root = await realpath(await worktreeRoot(directory, signal))
  const blocked = (message: string) => ({ started: false, message })
  const previous = launches.get(root)
  if (pending.has(root) || previous?.running || previous?.waiting) return blocked("A Chappai launch is already running or waiting for services.")
  if ((previous?.retryAfter ?? 0) > Date.now()) return blocked("The previous launch just finished. Give the services time to come up.")
  pending.add(root)
  try {
    const config = await readConfig(root, signal)
    if (!config || config.errors.length) return blocked("This worktree needs a valid chappai.yaml.")
    const command = config.getIn(["commands", "start"])
    if (typeof command !== "string" || !command.trim()) {
      return blocked("Set commands.start in chappai.yaml before starting services.")
    }
    if (!configName(config, "workspace")?.trim()) {
      const gitDir = await stat(join(root, ".git"), { throwIfNoEntry: false })
      if (gitDir) {
        const branch = await run("git", ["-C", root, "symbolic-ref", "--quiet", "--short", "HEAD"], {
          signal,
          timeout: 2_000,
        }).catch((error) => {
          if (error.code === 1) return undefined
          throw error
        })
        if (!branch) {
          return blocked("This worktree has a detached HEAD. Create or switch to a named branch, set workspace.name in chappai.yaml, or start manually with chappai up --name <name>.")
        }
      }
    }
    let registered: typeof registeredWorkspace.Type | undefined
    try {
      registered = await inspectWorkspace(root, signal, "listeners")
    } catch (error) {
      if ((error as { stderr?: string }).stderr?.includes("unexpected argument '--listeners-only'")) {
        return blocked("Update Chappai to 0.5.0 or newer to verify startup from OpenCode.")
      }
      if (!isUnregistered(error)) throw error
    }
    if (registered?.services.some((service) => service.listener_state !== "down")) {
      return blocked("A service is listening, or Chappai could not confirm its port is free. Check the stack before starting another copy.")
    }

    signal.throwIfAborted()
    const launch: Launch = { running: true, waiting: true, message: "Waiting for services…", output: "" }
    launches.delete(root)
    launches.set(root, launch)
    for (const [path, previous] of launches) {
      if (launches.size <= 32) break
      if (!previous.running && !previous.waiting) launches.delete(path)
    }
    const child = spawn("chappai", ["up"], { cwd: root, stdio: ["ignore", "pipe", "pipe"] })
    const capture = (text: string) => {
      launch.output = stripVTControlCharacters(launch.output + text).slice(-16_384)
    }
    child.stdout.setEncoding("utf8").on("data", capture)
    child.stderr.setEncoding("utf8").on("data", capture)
    const verification = new AbortController()
    function fail(message: string) {
      launch.waiting = false
      launch.message = message
      verification.abort()
    }
    child.once("error", (error) => {
      fail(`Could not launch Chappai: ${error.message}`)
    })
    child.once("exit", (code, termSignal) => {
      if (code !== 0) fail(`Chappai start command exited (${termSignal ?? code}). Check the startup output.`)
    })
    // A wrapper can exit before a background child closes the inherited pipes.
    child.once("close", () => {
      launch.running = false
      launch.retryAfter = Date.now() + 5_000
    })
    void waitForReadiness(root, launch, AbortSignal.any([
      verification.signal,
      AbortSignal.timeout(startupTimeout),
    ]))
    return { started: true, message: launch.message }
  } finally {
    pending.delete(root)
  }
}

export default Plugin.define({
  id: "chappai",
  async setup(ctx) {
    const skill = await loadSkill()
    await ctx.skill.transform((editor) => {
      if (!editor.get(skill.id)) editor.add(skill)
    })

    await ctx.session.hook("context", async (event) => {
      const session = await ctx.session.get({ sessionID: event.sessionID })
      const root = await worktreeRoot(session.location.directory)
      const config = await stat(join(root, "chappai.yaml"), { throwIfNoEntry: false }).catch(() => undefined)
      if (config?.isFile()) {
        event.system.push({
          type: "text",
          text: "This worktree is configured for Chappai. When asked to start its services, run `chappai up` in this worktree. Use `chappai workspace info --json` to find the assigned service ports and URLs.",
        })
      }
    })

    await ctx.rpc.register(Chappai, {
      async start({ sessionID }, { signal }) {
        const session = await ctx.session.get({ sessionID })
        return startWorkspace(session.location.directory, signal)
      },
      async workspace({ sessionID }, { signal }): Promise<WorkspaceResult> {
        const session = await ctx.session.get({ sessionID })
        const root = await realpath(await worktreeRoot(session.location.directory, signal))
        try {
          const { project, workspace, path, services } = await inspectWorkspace(root, signal)
          const config = await readConfig(path, signal)
          const launch = launches.get(path)
          return { state: "ready", info: { project, workspace, services: orderServices(config, services) }, ...(launch && { launch }) }
        } catch (error) {
          const failure = error as NodeJS.ErrnoException & { stderr?: string }
          if (failure.code === "ENOENT") return { state: "missing-cli" }
          if (isUnregistered(error)) {
            const config = await readConfig(root, signal)
            if (!config) return { state: "unconfigured" }
            const launch = launches.get(root)
            return {
              state: "unregistered",
              ...(launch && { launch }),
              info: {
                project: configName(config, "project"),
                workspace: configName(config, "workspace") ?? basename(root),
                services: orderServices(config),
              },
            }
          }
          throw error
        }
      },
    })
  },
})
