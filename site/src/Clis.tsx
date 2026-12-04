// The supported agent CLIs, with the app's own marks (copies of assets/*-symbol.png).
export const clis = {
  claude: { name: "Claude Code", icon: "/cli/claude-code.png" },
  codex: { name: "Codex", icon: "/cli/openai.png" },
  antigravity: { name: "Antigravity", icon: "/cli/antigravity.png" },
  opencode: { name: "OpenCode", icon: "/cli/opencode.png" },
  grok: { name: "Grok", icon: "/cli/grok.png" },
};

export function CliRow() {
  return (
    <ul aria-label="Supported agent CLIs" className="relative mt-8 flex flex-wrap justify-center gap-3">
      {Object.values(clis).map(({ name, icon }) => (
        <li key={name} data-fire className="flex items-center gap-2 rounded-full border border-edge bg-ink/85 px-4 py-1.5 text-sm text-slate-200">
          <img src={icon} alt="" width={20} height={20} />
          {name}
        </li>
      ))}
    </ul>
  );
}
