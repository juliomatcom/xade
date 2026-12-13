import type { TFunction } from "i18next";
import { downloadSizes, idleMemory } from "./benchmarks";

// When the T3 Code details other than sizes and measurements were checked.
export const checked = "November 29, 2026";

const { mac, linuxX64 } = downloadSizes;
const mb = (size: number) => `${size.toFixed(1)} MB`;
const mib = (size: number) => `${size.toFixed(0)} MiB`;

// The copy is functions of `t`, since a module cannot call hooks.
export const stats = (t: TFunction): [value: string, label: string][] => [
  [mb(mac.xade), t("t3.stats.download")],
  ["0", t("t3.stats.electron")],
  ["0", t("t3.stats.telemetry")],
];

// macOS (Apple Silicon) download: both .zip.
export const downloads: [name: string, megabytes: number][] = [["Xade Code", mac.xade], ["T3 Code", mac.t3]];

export const reasons = (t: TFunction): [title: string, text: string][] => [
  [t("t3.reasons.team.title"), t("t3.reasons.team.text")],
  [t("t3.reasons.small.title"), t("t3.reasons.small.text", { mac: mb(mac.xade), linux: mb(linuxX64.xade) })],
  [t("t3.reasons.telemetry.title"), t("t3.reasons.telemetry.text")],
  [t("t3.reasons.screen.title"), t("t3.reasons.screen.text")],
  [t("t3.reasons.diff.title"), t("t3.reasons.diff.text")],
  [t("t3.reasons.switch.title"), t("t3.reasons.switch.text")],
];

export const rows = (t: TFunction): [topic: string, xade: string, t3: string][] => [
  [t("t3.rows.models.topic"), t("t3.rows.models.xade"), t("t3.rows.models.t3")],
  [t("t3.rows.size.topic"), t("t3.rows.size.xade", { mac: mb(mac.xade), linux: mb(linuxX64.xade) }), t("t3.rows.size.t3", { mac: mb(mac.t3), linux: mb(linuxX64.t3) })],
  [t("t3.rows.memory.topic"), t("t3.rows.memory.xade", { mem: mib(idleMemory.xade) }), t("t3.rows.memory.t3", { mem: mib(idleMemory.t3) })],
  [t("t3.rows.telemetry.topic"), t("t3.rows.telemetry.xade"), t("t3.rows.telemetry.t3")],
  [t("t3.rows.app.topic"), t("t3.rows.app.xade"), t("t3.rows.app.t3")],
];

export const questions = (t: TFunction): [question: string, answer: string][] => [
  [t("t3.questions.best.q"), t("t3.questions.best.a")],
  [t("t3.questions.electron.q"), t("t3.questions.electron.a", { mac: mb(mac.xade) })],
  [t("t3.questions.telemetry.q"), t("t3.questions.telemetry.a")],
  [t("t3.questions.setup.q"), t("t3.questions.setup.a")],
];

export const sources = (t: TFunction): [label: string, url: string][] => [
  [t("t3.sources.t3Releases"), "https://github.com/pingdotgg/t3code/releases/latest"],
  [t("t3.sources.xadeReleases"), "https://github.com/juliomatcom/xade-code/releases/latest"],
  [t("t3.sources.architecture"), "https://github.com/pingdotgg/t3code/blob/main/docs/internals/01_architecture.md"],
  [t("t3.sources.telemetry"), "https://github.com/pingdotgg/t3code/blob/main/docs/user/telemetry.md"],
  [t("t3.sources.subagents"), "https://github.com/pingdotgg/t3code/blob/main/docs/user/subagents.md"],
];
