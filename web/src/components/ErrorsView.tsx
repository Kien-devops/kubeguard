import { useEffect, useMemo, useState } from 'react'
import { Check, Copy, Download, Search, Terminal } from 'lucide-react'
import type { ErrorComponent, ErrorRecord, ErrorSeverity } from '../types'
import { copyToClipboard, downloadFile, formatErrorMarkdown, stripAnsi } from '../utils/export'

interface ErrorsViewProps {
  errors: ErrorRecord[]
  selectedComponent: ErrorComponent | 'all'
  onSelectedComponentChange: (component: ErrorComponent | 'all') => void
}

const COMPONENTS: Array<ErrorComponent | 'all'> = [
  'all',
  'ControlPlane',
  'Node',
  'Workload',
  'Pod',
  'Network',
  'Storage',
  'Logs',
]

export function ErrorsView({
  errors,
  selectedComponent,
  onSelectedComponentChange,
}: ErrorsViewProps) {
  const [namespace, setNamespace] = useState<string>('all')
  const [severity, setSeverity] = useState<ErrorSeverity | 'all'>('all')
  const [search, setSearch] = useState<string>('')
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [copiedKey, setCopiedKey] = useState<string | null>(null)

  const namespaces = useMemo(() => {
    const set = new Set<string>()
    for (const err of errors) {
      set.add(err.namespace ?? 'cluster')
    }
    return ['all', ...Array.from(set).sort()]
  }, [errors])

  useEffect(() => {
    if (namespace !== 'all' && !namespaces.includes(namespace)) {
      setNamespace('all')
    }
  }, [namespace, namespaces])

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase()
    return errors.filter((err) => {
      const errNs = err.namespace ?? 'cluster'
      if (namespace !== 'all' && errNs !== namespace) return false
      if (severity !== 'all' && err.severity !== severity) return false
      if (selectedComponent !== 'all' && err.component !== selectedComponent) return false
      if (q) {
        const hay = `${err.resourceKind} ${err.resourceName} ${errNs} ${err.symptom}`.toLowerCase()
        if (!hay.includes(q)) return false
      }
      return true
    })
  }, [errors, namespace, severity, selectedComponent, search])

  const activeError = useMemo(() => {
    if (filtered.length === 0) return null
    return filtered.find((e) => e.id === selectedId) ?? filtered[0]
  }, [filtered, selectedId])

  const handleCopy = async (key: string, text: string) => {
    const ok = await copyToClipboard(text)
    if (ok) {
      setCopiedKey(key)
      setTimeout(() => setCopiedKey((prev) => (prev === key ? null : prev)), 1800)
    }
  }

  const exportUrl = (format: 'md' | 'json') => {
    const params = new URLSearchParams({ format })
    if (namespace !== 'all') params.set('namespace', namespace)
    if (severity !== 'all') params.set('severity', severity)
    if (selectedComponent !== 'all') params.set('component', selectedComponent)
    return `/api/errors/export?${params.toString()}`
  }

  const copyAllMarkdown = () => {
    const md = filtered.map(formatErrorMarkdown).join('\n\n---\n\n')
    handleCopy('all-md', md || 'No active errors.')
  }

  return (
    <div className="space-y-4">
      {/* Filter & Export Bar */}
      <div className="border border-zinc-800 bg-zinc-900/70 rounded-lg p-3 flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative">
            <Search className="w-3.5 h-3.5 text-zinc-500 absolute left-2.5 top-2.5" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search resource or symptom..."
              className="bg-zinc-950 border border-zinc-800 rounded pl-8 pr-3 py-1.5 text-xs text-zinc-200 placeholder:text-zinc-500 focus:outline-none focus:border-slate-500 w-56"
            />
          </div>

          <select
            value={namespace}
            onChange={(e) => setNamespace(e.target.value)}
            className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 text-xs font-mono text-zinc-200 focus:outline-none focus:border-slate-500"
          >
            {namespaces.map((ns) => (
              <option key={ns} value={ns}>
                ns: {ns}
              </option>
            ))}
          </select>

          <select
            value={selectedComponent}
            onChange={(e) =>
              onSelectedComponentChange(e.target.value as ErrorComponent | 'all')
            }
            className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 text-xs font-mono text-zinc-200 focus:outline-none focus:border-slate-500"
          >
            {COMPONENTS.map((c) => (
              <option key={c} value={c}>
                comp: {c}
              </option>
            ))}
          </select>

          <select
            value={severity}
            onChange={(e) => setSeverity(e.target.value as ErrorSeverity | 'all')}
            className="bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1.5 text-xs font-mono text-zinc-200 focus:outline-none focus:border-slate-500"
          >
            <option value="all">sev: all</option>
            <option value="Critical">sev: Critical</option>
            <option value="Warning">sev: Warning</option>
          </select>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={copyAllMarkdown}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-700 bg-zinc-950 hover:bg-zinc-800 text-xs text-zinc-200"
          >
            {copiedKey === 'all-md' ? (
              <Check className="w-3.5 h-3.5 text-emerald-400" />
            ) : (
              <Copy className="w-3.5 h-3.5 text-zinc-400" />
            )}
            Copy All MD
          </button>
          <a
            href={exportUrl('md')}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-700 bg-zinc-950 hover:bg-zinc-800 text-xs text-zinc-200"
          >
            <Download className="w-3.5 h-3.5 text-zinc-400" />
            Export MD
          </a>
          <a
            href={exportUrl('json')}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-700 bg-zinc-950 hover:bg-zinc-800 text-xs text-zinc-200"
          >
            <Download className="w-3.5 h-3.5 text-zinc-400" />
            Export JSON
          </a>
        </div>
      </div>

      {/* Main Split View */}
      {filtered.length === 0 ? (
        <div className="border border-zinc-800 bg-zinc-900/40 rounded-lg p-10 text-center">
          <p className="text-sm text-zinc-300">No active system errors match the current filter.</p>
          <p className="font-mono text-xs text-zinc-500 mt-1">
            Cluster resources are healthy or waiting for watcher sync.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-4">
          {/* Error List */}
          <div className="lg:col-span-5 border border-zinc-800 bg-zinc-900/50 rounded-lg divide-y divide-zinc-800/80 max-h-[680px] overflow-y-auto">
            {filtered.map((err) => {
              const selected = activeError?.id === err.id
              const isCritical = err.severity === 'Critical'
              return (
                <button
                  key={err.id}
                  type="button"
                  onClick={() => setSelectedId(err.id)}
                  className={`w-full text-left p-3.5 transition-colors ${
                    selected ? 'bg-zinc-800/80' : 'hover:bg-zinc-900'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2 mb-1">
                    <span
                      className={`font-mono text-[11px] px-1.5 py-0.5 rounded border ${
                        isCritical
                          ? 'border-red-500/40 bg-red-500/10 text-red-300'
                          : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
                      }`}
                    >
                      {err.severity}
                    </span>
                    <span className="font-mono text-[11px] text-zinc-400">
                      {err.component} · {err.namespace ?? 'cluster'}
                    </span>
                  </div>
                  <div className="font-mono text-xs font-medium text-zinc-100 truncate">
                    {err.resourceKind}/{err.resourceName}
                  </div>
                  <p className="text-xs text-zinc-400 line-clamp-2 mt-1">{err.symptom}</p>
                </button>
              )
            })}
          </div>

          {/* Detail Inspector */}
          {activeError && (
            <div className="lg:col-span-7 border border-zinc-800 bg-zinc-900/60 rounded-lg p-5 space-y-5 max-h-[680px] overflow-y-auto">
              <div className="flex flex-wrap items-start justify-between gap-3 border-b border-zinc-800 pb-4">
                <div>
                  <div className="flex items-center gap-2">
                    <span
                      className={`font-mono text-xs px-2 py-0.5 rounded border ${
                        activeError.severity === 'Critical'
                          ? 'border-red-500/40 bg-red-500/10 text-red-300'
                          : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
                      }`}
                    >
                      {activeError.severity}
                    </span>
                    <span className="font-mono text-xs text-zinc-400">
                      {activeError.component}
                    </span>
                  </div>
                  <h2 className="font-mono text-base font-semibold text-zinc-100 mt-2">
                    {activeError.resourceKind}/{activeError.resourceName}
                  </h2>
                  <p className="font-mono text-xs text-zinc-400 mt-0.5">
                    namespace: {activeError.namespace ?? 'cluster'} · {activeError.timestamp}
                  </p>
                </div>

                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() =>
                      handleCopy(`md-${activeError.id}`, formatErrorMarkdown(activeError))
                    }
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-700 bg-zinc-950 hover:bg-zinc-800 text-xs text-zinc-200"
                  >
                    {copiedKey === `md-${activeError.id}` ? (
                      <Check className="w-3.5 h-3.5 text-emerald-400" />
                    ) : (
                      <Copy className="w-3.5 h-3.5 text-zinc-400" />
                    )}
                    Copy Markdown
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      downloadFile(
                        JSON.stringify(activeError, null, 2),
                        `${activeError.id}.json`,
                        'application/json',
                      )
                    }
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded border border-zinc-700 bg-zinc-950 hover:bg-zinc-800 text-xs text-zinc-200"
                  >
                    <Download className="w-3.5 h-3.5 text-zinc-400" />
                    JSON
                  </button>
                </div>
              </div>

              <div>
                <h3 className="text-xs uppercase tracking-wider text-zinc-400 mb-1.5">Symptom</h3>
                <div className="bg-zinc-950 border border-zinc-800 rounded p-3 font-mono text-xs text-zinc-200">
                  {activeError.symptom}
                </div>
              </div>

              <div>
                <h3 className="text-xs uppercase tracking-wider text-zinc-400 mb-1.5">
                  Recent Kubernetes Events ({activeError.events.length})
                </h3>
                {activeError.events.length === 0 ? (
                  <p className="font-mono text-xs text-zinc-500">No recent events attached.</p>
                ) : (
                  <div className="space-y-1.5">
                    {activeError.events.map((ev, idx) => (
                      <div
                        key={idx}
                        className="bg-zinc-950 border border-zinc-800 rounded p-2.5 font-mono text-xs"
                      >
                        <div className="flex items-center justify-between text-zinc-400 mb-1">
                          <span className="text-amber-300">
                            {ev.reason} ({ev.eventType ?? 'Normal'})
                          </span>
                          <span>{ev.lastSeen ?? ''}</span>
                        </div>
                        <p className="text-zinc-300">{ev.message}</p>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {activeError.logSnippet && (
                <div>
                  <h3 className="text-xs uppercase tracking-wider text-zinc-400 mb-1.5">
                    Extracted Log Snippet (current / --previous)
                  </h3>
                  <pre className="bg-zinc-950 border border-zinc-800 rounded p-3 font-mono text-xs text-red-200/90 overflow-x-auto whitespace-pre-wrap">
                    {stripAnsi(activeError.logSnippet)}
                  </pre>
                </div>
              )}

              {activeError.suggestedCommands.length > 0 && (
                <div>
                  <h3 className="text-xs uppercase tracking-wider text-zinc-400 mb-1.5 flex items-center gap-1.5">
                    <Terminal className="w-3.5 h-3.5" />
                    Suggested kubectl Commands
                  </h3>
                  <div className="space-y-1.5">
                    {activeError.suggestedCommands.map((cmd, idx) => (
                      <div
                        key={idx}
                        className="flex items-center justify-between gap-2 bg-zinc-950 border border-zinc-800 rounded px-3 py-2 font-mono text-xs text-slate-200"
                      >
                        <code className="truncate">{cmd}</code>
                        <button
                          type="button"
                          onClick={() => handleCopy(`cmd-${idx}`, cmd)}
                          className="text-zinc-400 hover:text-zinc-200 shrink-0"
                          title="Copy command"
                        >
                          {copiedKey === `cmd-${idx}` ? (
                            <Check className="w-3.5 h-3.5 text-emerald-400" />
                          ) : (
                            <Copy className="w-3.5 h-3.5" />
                          )}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  )
}
