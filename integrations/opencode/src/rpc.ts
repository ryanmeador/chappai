import { Rpc } from "@opencode/plugin/rpc"
import { Schema } from "effect"

const health = Schema.Literals(["up", "down", "unknown"])

export const registeredWorkspace = Schema.Struct({
  project: Schema.String,
  workspace: Schema.String,
  path: Schema.String,
  ready: Schema.optionalKey(Schema.Boolean),
  services: Schema.Array(Schema.Struct({
    name: Schema.String,
    target: Schema.String,
    url: Schema.NullOr(Schema.String),
    state: Schema.optionalKey(health),
    listener_state: Schema.optionalKey(health),
    required_for_startup: Schema.optionalKey(Schema.Boolean),
  })),
})

const workspaceView = Schema.Struct({
  project: Schema.NullOr(Schema.String),
  workspace: Schema.String,
  services: Schema.Array(Schema.Struct({
    name: Schema.String,
    target: Schema.NullOr(Schema.String),
    url: Schema.NullOr(Schema.String),
    state: Schema.Union([health, Schema.Literal("unprovisioned")]),
    listener_state: Schema.optionalKey(health),
  })),
})
export type WorkspaceView = typeof workspaceView.Type

const launchStatus = Schema.Struct({
  running: Schema.Boolean,
  waiting: Schema.Boolean,
  message: Schema.String,
  output: Schema.String,
})

const workspaceResult = Schema.Union([
  Schema.Struct({
    state: Schema.Literals(["ready", "unregistered"]),
    info: workspaceView,
    launch: Schema.optionalKey(launchStatus),
  }),
  Schema.Struct({ state: Schema.Literals(["missing-cli", "unconfigured"]) }),
])
export type WorkspaceResult = typeof workspaceResult.Type
const startResult = Schema.Struct({ started: Schema.Boolean, message: Schema.String })
export type StartResult = typeof startResult.Type
const sessionInput = Schema.toStandardSchemaV1(Schema.Struct({ sessionID: Schema.String }))

export const Chappai = Rpc.define({
  id: "chappai",
  methods: {
    workspace: {
      input: sessionInput,
      output: Schema.toStandardSchemaV1(workspaceResult),
    },
    start: {
      input: sessionInput,
      output: Schema.toStandardSchemaV1(startResult),
    },
  },
  events: {},
})
