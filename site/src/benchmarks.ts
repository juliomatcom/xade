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

const releases: Chart["sources"] = [
  ["Xade releases", "https://github.com/juliomatcom/xade/releases"],
  ["T3 Code releases", "https://github.com/pingdotgg/t3code/releases"],
];

export const charts: Chart[] = [
  {
    tab: "Memory and CPU",
    title: "2.6x less memory at idle",
    metrics: [
      { label: "Idle memory", unit: "MiB", digits: 0, ...idleMemory, detail: "Range: Xade 136–311, T3 Code 622–809" },
      { label: "Idle CPU, share of one core", unit: "%", digits: 2, ...idleCpu, detail: "Range: Xade 0.48–0.77, T3 Code 0.71–2.47" },
    ],
    footnote:
      `Measured by Xade's author on ${measured}: Xade 0.10.0 and T3 Code (Beta) 0.1.13 on an Apple M5 Pro (18-core CPU), 48 GB RAM, macOS 27.2. Median of 3 runs. Memory is the physical footprint of all app processes 60 s after launch; CPU covers the next 60 s. Other apps stayed open. Xade held more history (10,408 messages against 2,319), and window sizes differed slightly. Start time was not measured.`,
    sources: releases,
  },
  {
    tab: "Download size",
    title: "Over 10x smaller to download",
    metrics: [
      { label: "macOS (Apple Silicon)", unit: "MB", digits: 1, ...downloadSizes.mac },
      { label: "Linux x86_64", unit: "MB", digits: 1, ...downloadSizes.linuxX64 },
      { label: "Linux aarch64", unit: "MB", digits: 1, ...downloadSizes.linuxArm },
    ],
    footnote:
      `Desktop app downloads: Xade 0.10.0 and the smallest T3 Code 0.1.13 desktop package per platform (.zip on macOS, .deb on Linux). 1 MB is 1,000,000 bytes. Checked ${measured}.`,
    sources: releases,
  },
];
