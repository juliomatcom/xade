import type { TFunction } from "i18next";

// Measured comparisons shown on the landing page. Update each footnote with its numbers.
export type Metric = {
  label: string;
  // Metrics with the same unit share one zero-based scale.
  unit: string;
  digits: number;
  xade: number;
  t3: number;
  detail?: string;
};

export type Chart = {
  tab: string;
  title: string;
  metrics: Metric[];
  footnote: string;
  sources: [label: string, url: string][];
};

// Also quoted in the text of the comparison page and the FAQ.
export const measured = "November 30, 2026";
// Medians on macOS: MiB of physical footprint, and percent of one core.
export const idleMemory = { xade: 307.1, t3: 805.4 };
const idleCpu = { xade: 0.68, t3: 2.46 };
// Download sizes in MB, against the smallest T3 Code desktop package per platform.
export const downloadSizes = {
  mac: { xade: 16.2, t3: 229.0 },
  linuxX64: { xade: 20.0, t3: 208.5 },
  linuxArm: { xade: 19.4, t3: 198.0 },
};

// The charts, in the active language.
export function getCharts(t: TFunction): Chart[] {
  const releases: Chart["sources"] = [
    [t("home.charts.sourceXade"), "https://github.com/juliomatcom/xade-code/releases"],
    [t("home.charts.sourceT3"), "https://github.com/pingdotgg/t3code/releases"],
  ];
  return [
    {
      tab: t("home.charts.memory.tab"),
      title: t("home.charts.memory.title"),
      metrics: [
        { label: t("home.charts.memory.idleMemory"), unit: "MiB", digits: 0, ...idleMemory, detail: t("home.charts.memory.idleMemoryDetail") },
        { label: t("home.charts.memory.idleCpu"), unit: "%", digits: 2, ...idleCpu, detail: t("home.charts.memory.idleCpuDetail") },
      ],
      footnote: t("home.charts.memory.footnote", { measured }),
      sources: releases,
    },
    {
      tab: t("home.charts.size.tab"),
      title: t("home.charts.size.title"),
      metrics: [
        { label: "macOS (Apple Silicon)", unit: "MB", digits: 1, ...downloadSizes.mac },
        { label: "Linux x86_64", unit: "MB", digits: 1, ...downloadSizes.linuxX64 },
        { label: "Linux aarch64", unit: "MB", digits: 1, ...downloadSizes.linuxArm },
      ],
      footnote: t("home.charts.size.footnote", { measured }),
      sources: releases,
    },
  ];
}
