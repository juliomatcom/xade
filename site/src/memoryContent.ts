// When the details of other products were checked.
export const checked = "December 1, 2026";

export const heading = "Shared memory for your agents";
export const headingAccent = "across sessions and models";

export const intro =
  "Xade Shared Memory keeps the facts your agents need, such as a project's conventions or a decision you made, in plain Markdown files on your machine. Claude Code, Codex, Antigravity, OpenCode, Grok and GitHub Copilot read the same files in every session you create in Xade.";

export const problem: { title: string; body: string } = {
  title: "Agents forget between sessions and between models",
  body: "Each new session starts with no memory of the last one, and a model you switch to starts with none of what the previous model learned. You end up repeating the same conventions, paths and decisions. Shared Memory keeps them in one place that every session in Xade reads.",
};

export const stepsTitle = "How it works";

export const steps: [title: string, text: string][] = [
  ["Six CLIs, one memory", "The same memory reaches Claude Code, Codex, Antigravity, OpenCode, Grok and GitHub Copilot, in single sessions and Multi-Session teams created in Xade. There is no MCP server, no database, no extra service and no account, and the vendor CLIs are not patched."],
  ["Plain files on your disk", "Memory is Markdown in your Xade data folder: one file for all workspaces, one per workspace and one per saved team. Headings and other text are your own notes. Open the files in Xade or in any editor."],
  ["Read once, cache-safe", "Memory is read when a new provider conversation starts and goes in front of its first prompt. Resumed and imported sessions do not get it. Running sessions do not change, so provider prompt caches stay intact, and new sessions see the latest memory."],
  ["Proposals, Save and Undo", "When a model asks to remember something, Xade shows a card. A workspace save or removal that the model marks as requested by you, in a turn you started, is applied at once, with Undo. Anything else waits for a click on Save or Dismiss."],
  ["Secret guard and limits", "A guard refuses invalid keys and text that looks like a secret, such as API keys, tokens and private keys. It is a heuristic, not a guarantee. Each scope holds up to 4 KB of entries, and a save over the limit is refused, never cut silently."],
  ["Zero-token commands", "Type /remember or /forget in the message box and Xade answers without calling a model, so the command costs no tokens. A short confirmation with Undo and Open appears above the box."],
];

export const example: { title: string; file: string } = {
  title: "A workspace memory file",
  file: `# Workspace: /home/dev/project
- build-command: cargo test --workspace, then cargo clippy -- -D warnings
- api-style: handlers return Result<Json<T>, AppError>; no unwrap outside tests
- release-branch: ship from release/* only; main is protected
- db-migrations: add a new numbered file under migrations/, never edit an old one`,
};

export const commands: [command: string, meaning: string][] = [
  ["/remember <text>", "Save a workspace memory. The key is made from the first words, or write /remember some-key: text to choose it."],
  ["/remember -g <text>", "Save a global memory, shared by all workspaces."],
  ["/forget <key>", "Remove a workspace memory by its key."],
  ["/forget -g <key>", "Remove a global memory by its key."],
  ["/remember -t <text>", "Save a team memory for the saved team this session uses. It is shared by that team in every workspace and applies at once."],
  ["/forget -t <key>", "Remove a team memory by its key."],
];

export const comparisonTitle = "How it compares";

export const columns = ["Xade Shared Memory", "Claude Code auto memory", "claude-mem", "Mem0 / Supermemory (MCP)"];

export const rows: [topic: string, xade: string, claudeCode: string, claudeMem: string, mcp: string][] = [
  [
    "Works across models",
    "Yes. Claude Code, Codex, Antigravity, OpenCode, Grok and GitHub Copilot read the same files, in sessions created in Xade.",
    "Documented for Claude Code only.",
    "Works with Claude Code, Codex, Cursor, OpenCode and 11 more agents. Some of them can only search.",
    "Any MCP client. Mem0 lists Claude, Claude Code, Codex, Cursor, Windsurf, VS Code and OpenCode. Supermemory lists ChatGPT web, Claude and Cursor.",
  ],
  [
    "Setup and infrastructure",
    "None. Built into Xade. Files stay on this machine unless you sync them.",
    "Built in and on by default in local sessions. No database or service.",
    "Plugin or npx install, a local background worker run by Bun, SQLite and Chroma, and Node 20.19+ or 22.12+.",
    "Mem0 offers a hosted service (account or API key) and self-hosted OpenMemory MCP. Supermemory is a hosted remote server with OAuth.",
  ],
  [
    "Extra tokens and calls",
    "Commands use no tokens. Memory goes in once with the first prompt of a new conversation, plus a few lines on how to save.",
    "Session start loads the first 200 lines or 25 KB of MEMORY.md. Topic files are read on demand.",
    "A second observer model writes observations and summaries. A compact index loads at session start, about 50 to 100 tokens per result.",
    "The agent calls memory tools, so saves and recalls are tool calls. Token cost is not stated on these pages.",
  ],
  [
    "Readable and editable",
    "Plain Markdown in your data folder, editable in Xade or any editor.",
    "Plain Markdown in ~/.claude/projects/<project>/memory/ that you can edit or delete.",
    "Stored in a database that you manage through a web viewer.",
    "Mem0 keeps memories in your account, viewable in its dashboard, with update and delete tools. Supermemory has a forget tool.",
  ],
  [
    "Approval, undo and secrets",
    "Proposals are saved only after a click. Undo and Dismiss last until Xade closes. A heuristic guard refuses secret-like text.",
    "The page describes no confirmation step or secret filtering. You can edit or delete the memory files.",
    "Capture is automatic. Approval and undo are not stated. Text inside <private> tags is never stored.",
    "The agent can decide for itself when to save. Supermemory's optional widget saves only after you submit it. Secret filtering is not stated.",
  ],
  [
    "Several sessions at once",
    "Writes are safe across sessions and Xade processes (file lock, atomic rename). Running sessions get no updates; new sessions read the latest memory.",
    "Worktrees and subdirectories of one git repository share one directory. Concurrent writes are not addressed.",
    "One local worker receives activity from the agent hooks. Concurrent writes are not described.",
    "Hosted memory is shared by the connected assistants. Supermemory organizes it into spaces.",
  ],
  [
    "Size and scale",
    "4 KB of entries per scope: 8 KB across global and workspace, up to 12 KB with a team scope. A full scope refuses saves. No search or semantic retrieval.",
    "Only the startup load is limited. No total size cap is stated, and topic files load on demand.",
    "SQLite storage with Chroma for semantic search. Its observation limit value is not stated.",
    "Hosted services with memory search tools, not limited to one machine. No limits are stated on these pages.",
  ],
];

export const questions: [question: string, answer: string][] = [
  ["Where is the memory stored?", "In plain Markdown files in Xade's data folder: global.md for all workspaces, one file per workspace, and one file per saved team. Only lines that start with \"- key: content\" are memory. Your other notes in those files are kept and never sent to a model."],
  ["Does it change prompt caching or cost tokens?", "It adds the memory text, capped at 4 KB per scope, to the first prompt of a new conversation, so those tokens are spent once. Running sessions get no updates, which keeps provider prompt caches intact. Commands use no tokens."],
  ["Can a model save without asking?", "Only in the workspace file, and only when the model marks a save or forget as requested by you in a turn you started. Those changes are applied at once and show an Undo card. Everything else, including any global or team change and anything a teammate's broadcast or the CLI starts, is a proposal that is saved only after you click Save. Changes you type yourself with /remember or /forget, in any scope, apply at once, and edits made in the Teams dialog apply at once too."],
  ["How do I turn it off?", "Set shared_memory to false in settings.json. The memory note, the reply tags and the /remember and /forget commands stop. The files stay on disk, and the top-left Memory menu still opens them. Saved teams keep their members and instructions, but their team memory is not sent."],
  ["Does it work in Multi-Session?", "Yes. Sessions created in Xade get it, Multi-Session members included. Resumed and imported sessions do not. Saved teams also have a team memory of their own, shared in every workspace. Changes triggered by a teammate's broadcast are proposals, not automatic saves."],
];

export const disclaimer =
  "Details may have changed since that date. Xade is not affiliated with or endorsed by Anthropic, claude-mem, Mem0 or Supermemory; their names and marks belong to them.";

export const sources: [label: string, url: string][] = [
  ["Claude Code memory docs", "https://code.claude.com/docs/en/memory"],
  ["claude-mem on GitHub", "https://github.com/thedotmack/claude-mem"],
  ["Mem0 MCP docs", "https://docs.mem0.ai/platform/mem0-mcp"],
  ["OpenMemory MCP docs", "https://docs.mem0.ai/openmemory/overview"],
  ["Supermemory MCP introduction", "https://supermemory.ai/docs/supermemory-mcp/introduction"],
  ["Supermemory MCP setup", "https://supermemory.ai/docs/supermemory-mcp/setup.md"],
];

export const callout: { title: string; body: string; link: string } = {
  title: "Shared memory across your agents",
  body: "Xade keeps what your agents should remember in plain Markdown files on your machine, and every new session you create in Xade reads them. A model's suggestions wait for your click. A workspace change it marks as your request, in a turn you started, is applied at once with Undo.",
  link: "See how Shared Memory works",
};
