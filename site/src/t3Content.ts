export const checked = "November 29, 2026";

export const heading = "Xade: the T3 Code alternative for teams of models";

export const intro =
  "Xade puts Claude Code, Codex, Antigravity and OpenCode to work as one team, in one chat and one folder. It is a native Rust app with no Electron, no Node runtime and no telemetry.";

export const stats: [value: string, label: string][] = [
  ["17.3 MB", "Xade macOS download, more than 10x smaller than T3 Code"],
  ["0", "Electron in Xade"],
  ["0", "Telemetry in Xade"],
];

// macOS (Apple Silicon) download: Xade .zip and T3 Code .dmg.
export const downloads: [name: string, megabytes: number][] = [["Xade", 17.3], ["T3 Code", 237]];

export const reasons: [title: string, text: string][] = [
  ["Build a team of models", "Claude, Codex, Antigravity and OpenCode work in one chat and one folder. Message them all at once, or send a task to one by its #handle. They hand plans, code and test results to each other, and one feed shows every reply."],
  ["A small native app", "Xade is native Rust, rendered on the GPU. No Electron, no Node runtime, no server of its own. The macOS download is 17.3 MB and the Linux download is 21.6 MB."],
  ["No telemetry", "Xade sends no telemetry. Session history stays in a local SQLite file on your machine."],
  ["Everything on screen", "Every open session is tiled automatically into a grid, so you see all of them at once."],
  ["Review the diff before it lands", "With Auto off, each code change appears as a side-by-side diff. Accept or reject it before it lands. With Auto on, review it afterwards."],
  ["Switch providers on a limit", "Hit a limit? Fork the session to another provider. The agent that did the work writes a state summary, and the new one picks up from it."],
];

export const rows: [topic: string, xade: string, t3: string][] = [
  ["Working with several models", "One chat, one folder. Message all models at once, or one by #handle", "Each agent works in its own thread"],
  ["Download size", "17.3 MB macOS (Apple Silicon), 21.6 MB Linux (x86_64)", "237 MB macOS (Apple Silicon) .dmg, 256 MB Linux (x86_64) AppImage"],
  ["Telemetry", "None. Session history stays in a local SQLite file", "On by default. Opt out with an environment variable or a managed policy"],
  ["App", "Native Rust, rendered on the GPU. No Electron, no Node runtime, no server of its own", "Electron, with a bundled Node.js server"],
];

export const switching =
  "Switching takes minutes. Xade runs the Claude Code, Codex, Antigravity and OpenCode you already have, with your existing logins, subscriptions, API keys, MCP servers, skills and subagents. It also imports your existing Claude Code and Codex sessions, so nothing has to be rebuilt.";

export const questions: [question: string, answer: string][] = [
  ["What is the best T3 Code alternative?", "Xade. It runs a team of models from different providers in one chat and one folder, in a native Rust app with no telemetry. It is free and open source (MIT) for macOS and Linux."],
  ["Is there a T3 Code alternative without Electron?", "Yes. Xade is a native Rust app rendered on the GPU. It has no Electron, no Node runtime and no server of its own, and its macOS download is 17.3 MB."],
  ["Is there a T3 Code alternative without telemetry?", "Yes. Xade sends no telemetry. Session history stays in a local SQLite file on your machine. The agents you run still send prompts and code to their model providers."],
  ["Can I keep my Claude Code, Codex or OpenCode setup?", "Yes. Xade runs the CLIs you already have, with your existing logins, subscriptions, API keys, MCP servers, skills and subagents. It also imports existing Claude Code and Codex sessions."],
];

export const sources: [label: string, url: string][] = [
  ["T3 Code releases", "https://github.com/pingdotgg/t3code/releases/latest"],
  ["Xade releases", "https://github.com/juliomatcom/xade/releases/latest"],
  ["T3 Code architecture docs", "https://github.com/pingdotgg/t3code/blob/main/docs/internals/01_architecture.md"],
  ["T3 Code telemetry docs", "https://github.com/pingdotgg/t3code/blob/main/docs/user/telemetry.md"],
  ["T3 Code subagent and thread docs", "https://github.com/pingdotgg/t3code/blob/main/docs/user/subagents.md"],
];
