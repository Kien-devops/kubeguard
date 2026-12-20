import { useState } from 'react'
import { Check, Eye, X } from 'lucide-react'
import { applyResourceYaml } from '../../api/client'
import { useToast } from '../../components/ToastProvider'
import type { ApplyResourceResult } from '../../types'
import { DiffViewer } from './DiffViewer'

const TEMPLATES: Record<string, string> = {
  Deployment: `apiVersion: apps/v1
kind: Deployment
metadata:
  name: my-app
  namespace: default
  labels:
    app: my-app
spec:
  replicas: 2
  selector:
    matchLabels:
      app: my-app
  template:
    metadata:
      labels:
        app: my-app
    spec:
      containers:
        - name: app
          image: nginx:1.27-alpine
          ports:
            - containerPort: 80
          resources:
            requests:
              cpu: 100m
              memory: 128Mi
            limits:
              cpu: 500m
              memory: 256Mi
          readinessProbe:
            httpGet:
              path: /
              port: 80
            initialDelaySeconds: 5
            periodSeconds: 10
`,
  Service: `apiVersion: v1
kind: Service
metadata:
  name: my-app
  namespace: default
spec:
  type: ClusterIP
  selector:
    app: my-app
  ports:
    - name: http
      port: 80
      targetPort: 80
`,
  Ingress: `apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: my-app
  namespace: default
spec:
  rules:
    - host: my-app.local
      http:
        paths:
          - path: /
            pathType: Prefix
            backend:
              service:
                name: my-app
                port:
                  number: 80
`,
  ConfigMap: `apiVersion: v1
kind: ConfigMap
metadata:
  name: my-config
  namespace: default
data:
  LOG_LEVEL: info
  APP_ENV: staging
`,
  CronJob: `apiVersion: batch/v1
kind: CronJob
metadata:
  name: nightly-check
  namespace: default
spec:
  schedule: "0 2 * * *"
  jobTemplate:
    spec:
      template:
        spec:
          restartPolicy: OnFailure
          containers:
            - name: check
              image: busybox:1.36
              command: ["sh", "-c", "date && echo ok"]
              resources:
                requests:
                  cpu: 50m
                  memory: 64Mi
                limits:
                  cpu: 200m
                  memory: 128Mi
`,
  Namespace: `apiVersion: v1
kind: Namespace
metadata:
  name: sandbox
  labels:
    environment: dev
`,
}

export function CreateResourceModal({
  open,
  onClose,
  defaultNamespace,
  onApplied,
}: {
  open: boolean
  onClose: () => void
  defaultNamespace?: string
  onApplied?: () => void
}) {
  const { pushToast } = useToast()
  const [templateKey, setTemplateKey] = useState<string>('Deployment')
  const [yaml, setYaml] = useState<string>(TEMPLATES.Deployment)
  const [namespace, setNamespace] = useState<string>(defaultNamespace ?? 'default')
  const [forceProtected, setForceProtected] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [preview, setPreview] = useState<ApplyResourceResult[] | null>(null)

  if (!open) return null

  const selectTemplate = (key: string) => {
    setTemplateKey(key)
    setYaml(TEMPLATES[key] ?? '')
    setPreview(null)
    setError(null)
  }

  const handleDryRun = async () => {
    setBusy(true)
    setError(null)
    try {
      const res = await applyResourceYaml({
        yaml,
        namespace: namespace.trim() || undefined,
        dryRun: true,
        forceProtected,
      })
      setPreview(res.results)
      pushToast(`Dry-run passed for ${res.results.length} resource(s)`, 'success')
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Dry-run failed')
      setPreview(null)
    } finally {
      setBusy(false)
    }
  }

  const handleApply = async () => {
    setBusy(true)
    setError(null)
    try {
      const res = await applyResourceYaml({
        yaml,
        namespace: namespace.trim() || undefined,
        dryRun: false,
        forceProtected,
      })
      pushToast(`Applied ${res.results.length} resource(s)`, 'success')
      setPreview(null)
      onApplied?.()
      onClose()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Apply failed')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
      <div className="w-full max-w-4xl max-h-[90vh] flex flex-col rounded-lg border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 shadow-xl">
        <div className="flex items-center justify-between px-4 py-3 border-b border-zinc-200 dark:border-zinc-800">
          <div>
            <h2 className="text-sm font-semibold tracking-tight">Create / Apply Kubernetes Resource</h2>
            <p className="text-[11px] text-zinc-500 font-mono">
              Server-Side Apply with mandatory Dry-Run &amp; Diff preview before write.
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-md text-zinc-500 hover:text-zinc-900 dark:hover:text-zinc-100 hover:bg-zinc-100 dark:hover:bg-zinc-900"
            aria-label="Close"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-4 space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="flex flex-wrap gap-1.5">
              {Object.keys(TEMPLATES).map((k) => (
                <button
                  key={k}
                  type="button"
                  onClick={() => selectTemplate(k)}
                  className={`px-2.5 py-1 rounded-md border text-[11px] font-mono transition-colors ${
                    templateKey === k
                      ? 'border-sky-500 bg-sky-500/10 text-sky-700 dark:text-sky-300'
                      : 'border-zinc-200 dark:border-zinc-800 text-zinc-600 dark:text-zinc-400 hover:bg-zinc-100 dark:hover:bg-zinc-900'
                  }`}
                >
                  {k}
                </button>
              ))}
            </div>
            <div className="ml-auto flex items-center gap-2">
              <label className="text-[11px] font-mono text-zinc-500">Default NS:</label>
              <input
                type="text"
                value={namespace}
                onChange={(e) => {
                  setNamespace(e.target.value)
                  setPreview(null)
                }}
                className="w-32 px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs font-mono"
              />
            </div>
          </div>

          <textarea
            value={yaml}
            onChange={(e) => {
              setYaml(e.target.value)
              setPreview(null)
            }}
            rows={14}
            spellCheck={false}
            className="w-full p-3 rounded-md border border-zinc-300 dark:border-zinc-800 bg-zinc-950 text-zinc-100 text-xs font-mono leading-relaxed focus:outline-none focus:ring-1 focus:ring-sky-500"
          />

          <label className="inline-flex items-center gap-2 text-[11px] font-mono text-zinc-500">
            <input
              type="checkbox"
              checked={forceProtected}
              onChange={(e) => setForceProtected(e.target.checked)}
              className="rounded border-zinc-400"
            />
            Allow mutation in protected namespaces (kube-system, kubeguard-system)
          </label>

          {error && (
            <div className="p-3 rounded-md border border-red-500/30 bg-red-500/5 text-xs font-mono text-red-600 dark:text-red-400">
              {error}
            </div>
          )}

          {preview && (
            <div className="space-y-3 pt-2 border-t border-zinc-200 dark:border-zinc-800">
              <div className="text-xs font-mono font-semibold text-emerald-700 dark:text-emerald-400">
                Dry-Run Preview ({preview.length} resource{preview.length === 1 ? '' : 's'})
              </div>
              {preview.map((r) => (
                <div key={`${r.kind}-${r.namespace ?? ''}-${r.name}`} className="space-y-1.5">
                  <div className="flex items-center justify-between text-xs font-mono">
                    <span className="font-semibold">
                      {r.action}: {r.kind}/{r.namespace ? `${r.namespace}/` : ''}
                      {r.name}
                    </span>
                    <span className="text-[11px] text-zinc-500">server-side dry-run</span>
                  </div>
                  <DiffViewer diff={r.diff} />
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="flex items-center justify-end gap-2 px-4 py-3 border-t border-zinc-200 dark:border-zinc-800">
          <button
            type="button"
            onClick={onClose}
            className="px-3 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 text-xs font-mono hover:bg-zinc-100 dark:hover:bg-zinc-900"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={busy || !yaml.trim()}
            onClick={handleDryRun}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-sky-500/50 bg-sky-500/10 text-sky-700 dark:text-sky-300 text-xs font-mono hover:bg-sky-500/20 disabled:opacity-50"
          >
            <Eye className="w-3.5 h-3.5" />
            {busy ? 'Running...' : 'Dry-Run & Diff'}
          </button>
          <button
            type="button"
            disabled={busy || !preview}
            onClick={handleApply}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-emerald-600 text-white text-xs font-mono hover:bg-emerald-500 disabled:opacity-40"
          >
            <Check className="w-3.5 h-3.5" />
            Apply to Cluster
          </button>
        </div>
      </div>
    </div>
  )
}
