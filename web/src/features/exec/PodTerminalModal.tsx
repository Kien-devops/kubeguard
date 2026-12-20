import { useEffect, useRef, useState } from 'react'
import { FitAddon } from '@xterm/addon-fit'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { TerminalSquare, X } from 'lucide-react'
import { buildExecWsUrl } from '../../api/client'

export function PodTerminalModal({
  open,
  namespace,
  podName,
  containers,
  onClose,
}: {
  open: boolean
  namespace: string
  podName: string
  containers: string[]
  onClose: () => void
}) {
  const termHostRef = useRef<HTMLDivElement | null>(null)
  const [container, setContainer] = useState<string>(containers[0] ?? '')
  const [shell, setShell] = useState<string>('/bin/sh')
  const [connected, setConnected] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    setContainer(containers[0] ?? '')
  }, [containers])

  useEffect(() => {
    if (!open || !termHostRef.current) return

    const term = new Terminal({
      cursorBlink: true,
      fontFamily: '"JetBrains Mono", "Geist Mono", ui-monospace, monospace',
      fontSize: 12,
      theme: {
        background: '#09090b',
        foreground: '#e4e4e7',
        cursor: '#38bdf8',
      },
    })
    const fitAddon = new FitAddon()
    term.loadAddon(fitAddon)
    term.open(termHostRef.current)
    fitAddon.fit()

    const url = buildExecWsUrl({
      namespace,
      pod: podName,
      container: container || undefined,
      shell,
    })
    setError(null)
    const ws = new WebSocket(url)

    ws.onopen = () => {
      setConnected(true)
      term.writeln(`\x1b[36m[kubeguard] connected to ${namespace}/${podName} (${shell})\x1b[0m`)
      ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
    }
    ws.onmessage = (ev) => {
      if (typeof ev.data === 'string') {
        term.write(ev.data)
      }
    }
    ws.onerror = () => {
      setError('WebSocket exec connection failed (check mutations/exec policy and API token).')
    }
    ws.onclose = () => {
      setConnected(false)
      term.writeln('\r\n\x1b[33m[kubeguard] session closed\x1b[0m')
    }

    const inputDisp = term.onData((data) => {
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: 'input', data }))
      }
    })

    const observer = new ResizeObserver(() => {
      fitAddon.fit()
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
      }
    })
    observer.observe(termHostRef.current)

    return () => {
      observer.disconnect()
      inputDisp.dispose()
      ws.close()
      term.dispose()
      setConnected(false)
    }
  }, [open, namespace, podName, container, shell])

  if (!open) return null

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
      <div className="w-full max-w-5xl h-[75vh] flex flex-col rounded-lg border border-zinc-800 bg-zinc-950 text-zinc-100 shadow-2xl overflow-hidden">
        <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5 border-b border-zinc-800 bg-zinc-900">
          <div className="flex items-center gap-2 text-xs font-mono">
            <TerminalSquare className="w-4 h-4 text-sky-400" />
            <span className="font-semibold">
              {namespace}/{podName}
            </span>
            <span
              className={`px-1.5 py-0.5 rounded text-[10px] ${
                connected
                  ? 'bg-emerald-500/20 text-emerald-300'
                  : 'bg-zinc-800 text-zinc-400'
              }`}
            >
              {connected ? 'CONNECTED' : 'DISCONNECTED'}
            </span>
          </div>
          <div className="flex items-center gap-2">
            {containers.length > 0 && (
              <select
                value={container}
                onChange={(e) => setContainer(e.target.value)}
                className="px-2 py-1 rounded border border-zinc-700 bg-zinc-950 text-[11px] font-mono"
              >
                {containers.map((c) => (
                  <option key={c} value={c}>
                    {c}
                  </option>
                ))}
              </select>
            )}
            <select
              value={shell}
              onChange={(e) => setShell(e.target.value)}
              className="px-2 py-1 rounded border border-zinc-700 bg-zinc-950 text-[11px] font-mono"
            >
              <option value="/bin/sh">/bin/sh</option>
              <option value="/bin/bash">/bin/bash</option>
              <option value="/bin/ash">/bin/ash</option>
            </select>
            <button
              type="button"
              onClick={onClose}
              className="p-1 rounded text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800"
              aria-label="Close terminal"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>
        {error && (
          <div className="px-4 py-2 bg-red-500/10 border-b border-red-500/30 text-xs font-mono text-red-300">
            {error}
          </div>
        )}
        <div ref={termHostRef} className="flex-1 p-2 overflow-hidden bg-zinc-950" />
      </div>
    </div>
  )
}
