// Structure and non-prose data for the Shared Memory page (site/shared-memory). Its copy lives under `memory.*` in en.json.

export const steps = ["clis", "files", "read", "proposals", "guard", "commands"] as const;

// A sample memory file, shown as an example and not translated. Its caption is `memory.how.exampleTitle`.
export const exampleFile = `# Workspace: /home/dev/project
- build-command: cargo test --workspace, then cargo clippy -- -D warnings
- api-style: handlers return Result<Json<T>, AppError>; no unwrap outside tests
- release-branch: ship from release/* only; main is protected
- db-migrations: add a new numbered file under migrations/, never edit an old one`;

// The CLI commands are not translated; `id` picks the meaning at `memory.how.commands.<id>`.
export const commands = [
  { command: "/remember <text>", id: "remember" },
  { command: "/remember -g <text>", id: "rememberGlobal" },
  { command: "/forget <key>", id: "forget" },
  { command: "/forget -g <key>", id: "forgetGlobal" },
  { command: "/remember -t <text>", id: "rememberTeam" },
  { command: "/forget -t <key>", id: "forgetTeam" },
] as const;

// Comparison rows, in order; the cells are `memory.compare.rows.<id>.<column>`.
export const rows = ["models", "setup", "tokens", "editable", "approval", "concurrent", "size"] as const;

export const questions = ["where", "cache", "save", "off", "multi"] as const;

export const sources = [
  { id: "claudeCode", url: "https://code.claude.com/docs/en/memory" },
  { id: "claudeMem", url: "https://github.com/thedotmack/claude-mem" },
  { id: "mem0", url: "https://docs.mem0.ai/platform/mem0-mcp" },
  { id: "openMemory", url: "https://docs.mem0.ai/openmemory/overview" },
  { id: "supermemoryIntro", url: "https://supermemory.ai/docs/supermemory-mcp/introduction" },
  { id: "supermemorySetup", url: "https://supermemory.ai/docs/supermemory-mcp/setup.md" },
] as const;
