import { downloadSizes } from "./benchmarks";

const { mac } = downloadSizes;

export const faq: [string, string][] = [
  ["What is Xade?", "Xade is a fast native desktop app, written in Rust, where a team of AI coding agents shares one window: they talk to each other and plan, build and review together while you lead. You can also run sessions side by side. The name is short for X-provider Agentic Development Environment and is pronounced \"zade\"."],
  ["Is Xade free? Do I need a subscription?", "Yes. Xade is 100% free and open source under the MIT License. There is no Xade subscription, account, or paywall; it simply runs the official agent CLIs you already have installed."],
  ["How does Xade compare to T3 Code (t3.codes)?", `Xade puts a team of models from Claude Code, Codex, Antigravity, OpenCode, Grok and GitHub Copilot in one chat and one folder. It is a native Rust app with no Electron and no Node runtime, and its macOS download is ${mac.xade.toFixed(1)} MB, more than 10x smaller than T3 Code's ${mac.t3.toFixed(0)} MB. Xade sends no telemetry, while T3 Code's usage telemetry is on by default (as of November 2026).`],
  ["How is a Multi-Session different from T3 Code?", "In T3 Code each agent works in its own thread. A Xade Multi-Session is a shared room where you talk to several peer models in one chat, all at once, with no gatekeeper agent in between."],
  ["Which AI coding agents does Xade support?", "Today Xade drives Claude Code, Codex, Antigravity, OpenCode, Grok and GitHub Copilot, plus Local models that run on your own computer, and a session can be forked from one to another."],
  ["Does my code stay on my machine?", "Xade has no telemetry and saves your session history on your machine. The agents you run still send prompts and code to their model providers, under your own account with each one."],
  ["Do I need a handoff.md file to pass work between agents?", "No. In a Multi-Session your agents share one window and one folder, and pass plans and results to each other with broadcasts, so you do not write a markdown file and carry it to the next agent."],
  ["What is a Multi-Session?", "A Multi-Session is a team of models in one window, working in the same folder. You message all of them or one by its #handle, and they pass plans and results to each other with broadcasts. The members are chosen when you start it, and Auto is on for each unless you turn it off."],
  ["Do the models in a Multi-Session see everything each other writes?", "No. A model's normal reply is shown only to you. Teammates receive only what it marks as a broadcast, and those are highlighted in the Team feed. After 12 broadcast rounds in a row, delivery pauses until you resume it or send a message."],
  ["Do I need API keys?", "No. Xade runs the agent CLIs you already have installed and logged in, so your existing CLI login, settings, CLAUDE.md files, MCP servers and skills all apply."],
  ["What platforms does Xade run on?", "macOS (Apple Silicon), Linux (x86_64 and aarch64) and Windows (x86_64). Linux needs a Vulkan-capable GPU driver."],
  ["Why is Xade fast?", "It is a single native Rust binary rendered on the GPU, with no Electron or web runtime."],
  ["Can I review the changes an agent makes?", "Yes. Every change appears in a side-by-side diff before it is applied. You can turn auto-approve on or off per session, and changes still show up for review afterwards."],
];
