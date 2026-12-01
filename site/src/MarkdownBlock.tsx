import hljs from "highlight.js/lib/core";
import markdown from "highlight.js/lib/languages/markdown";

hljs.registerLanguage("markdown", markdown);

export default function MarkdownBlock({
  title,
  code,
  className = "",
}: {
  title: string;
  code: string;
  className?: string;
}) {
  const html = hljs.highlight(code, { language: "markdown" }).value;
  return (
    <figure className={`overflow-hidden rounded-xl border border-edge bg-ink/90 ${className}`}>
      <figcaption className="flex items-center justify-between border-b border-edge bg-slab/60 px-4 py-2.5 font-mono text-xs text-slate-300">
        <span>{title}</span>
        <span className="text-slate-500">Markdown</span>
      </figcaption>
      <pre className="whitespace-pre-wrap break-words p-5 font-mono text-sm leading-7 text-slate-300">
        <code className="hljs language-markdown" dangerouslySetInnerHTML={{ __html: html }} />
      </pre>
    </figure>
  );
}
