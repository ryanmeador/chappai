import { copyFile, mkdir } from "node:fs/promises"

const source = new URL("../../../skills/chappai-setup/SKILL.md", import.meta.url)
const destination = new URL("../dist/skills/chappai-setup/SKILL.md", import.meta.url)
await mkdir(new URL(".", destination), { recursive: true })
await copyFile(source, destination)
await copyFile(new URL("../../../LICENSE", import.meta.url), new URL("../dist/LICENSE", import.meta.url))
