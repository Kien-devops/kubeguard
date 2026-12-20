export function DiffViewer({ diff }: { diff: string }) {
  if (!diff.trim()) {
    return (
      <div className="p-3 rounded-md border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900/50 text-xs font-mono text-zinc-500">
        No changes detected (live manifest matches desired state).
      </div>
    )
  }

  const lines = diff.split('\n')
  return (
    <pre className="p-3 rounded-md border border-zinc-200 dark:border-zinc-800 bg-zinc-950 text-zinc-200 text-[11px] font-mono leading-relaxed overflow-x-auto max-h-80 overflow-y-auto">
      {lines.map((line, idx) => {
        const isAdd = line.startsWith('+')
        const isDel = line.startsWith('-')
        const isHunk = line.startsWith('@@')
        const cls = isAdd
          ? 'bg-emerald-500/15 text-emerald-300'
          : isDel
            ? 'bg-red-500/15 text-red-300'
            : isHunk
              ? 'text-sky-400'
              : 'text-zinc-400'
        return (
          <div key={idx} className={`px-1.5 -mx-1.5 whitespace-pre ${cls}`}>
            {line}
          </div>
        )
      })}
    </pre>
  )
}
