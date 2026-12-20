import { useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { OctagonAlert, Shield } from 'lucide-react'
import {
  approveRemediation,
  fetchPolicies,
  fetchRemediations,
  setKillSwitch,
  updateAutoRemediationPolicy,
} from '../../api/client'
import { EmptyState, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'

export function PoliciesPage() {
  const { pushToast } = useToast()
  const queryClient = useQueryClient()

  const policiesQuery = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
  })

  const remQuery = useQuery({
    queryKey: ['remediations'],
    queryFn: fetchRemediations,
    refetchInterval: 10_000,
  })

  const [autoEnabled, setAutoEnabled] = useState(false)
  const [allowedNs, setAllowedNs] = useState('')
  const [cooldown, setCooldown] = useState(300)
  const [maxPerHour, setMaxPerHour] = useState(10)
  const [savingAuto, setSavingAuto] = useState(false)

  useEffect(() => {
    const ar = policiesQuery.data?.autoRemediation
    if (ar) {
      setAutoEnabled(ar.enabled)
      setAllowedNs(ar.allowedNamespaces.join(', '))
      setCooldown(ar.cooldownSeconds)
      setMaxPerHour(ar.maxActionsPerHour)
    }
  }, [policiesQuery.data?.autoRemediation])

  const handleDecision = async (id: string, approve: boolean) => {
    try {
      const updated = await approveRemediation(id, approve, 'ui-operator')
      pushToast(`Remediation ${updated.id}: ${updated.phase}`, 'info')
      remQuery.refetch()
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Action blocked', 'error')
    }
  }

  const handleKillSwitch = async (active: boolean) => {
    try {
      await setKillSwitch(active)
      pushToast(active ? 'Global kill switch ACTIVATED' : 'Kill switch released', active ? 'error' : 'success')
      await queryClient.invalidateQueries({ queryKey: ['policies'] })
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Failed to toggle kill switch', 'error')
    }
  }

  const handleSaveAuto = async () => {
    setSavingAuto(true)
    try {
      await updateAutoRemediationPolicy({
        enabled: autoEnabled,
        allowedNamespaces: allowedNs
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        cooldownSeconds: cooldown,
        maxActionsPerHour: maxPerHour,
      })
      pushToast('Updated auto-remediation policy', 'success')
      await queryClient.invalidateQueries({ queryKey: ['policies'] })
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Failed to save policy', 'error')
    } finally {
      setSavingAuto(false)
    }
  }

  const mut = policiesQuery.data?.mutations
  const auto = policiesQuery.data?.autoRemediation

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Policies, Mutations &amp; Auto-Remediation</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Least-privilege mutation guardrails, kill-switch-gated auto-remediation, and RemediationRun approvals.
        </p>
      </div>

      {policiesQuery.isLoading ? (
        <LoadingSkeleton rows={3} />
      ) : (
        policiesQuery.data && (
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
            {/* Mutations Status */}
            <div className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2.5 text-xs font-mono">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 font-semibold">
                  <Shield className="w-4 h-4 text-sky-500" /> Infrastructure Mutations
                </span>
                <StatusBadge
                  variant={mut?.effectiveEnabled ? 'warning' : 'healthy'}
                  label={mut?.effectiveEnabled ? 'ENABLED' : 'READ-ONLY'}
                />
              </div>
              <div className="space-y-1 text-[11px] text-zinc-600 dark:text-zinc-300">
                <div>KUBEGUARD_MUTATIONS_ENABLED: {String(mut?.enabled ?? false)}</div>
                <div>API Token Configured: {String(mut?.tokenConfigured ?? false)}</div>
                <div>Web Pod Exec Enabled: {String(mut?.execEnabled ?? false)}</div>
                <div>Protected Namespaces: {(mut?.protectedNamespaces ?? []).join(', ') || 'none'}</div>
                <div className="text-zinc-400">Secrets Access: ALWAYS BLOCKED (Zero-Trust)</div>
              </div>
            </div>

            {/* Remediation Execution Policy */}
            <div className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2.5 text-xs font-mono">
              <div className="flex items-center justify-between">
                <span className="font-semibold">Remediation Policy</span>
                <StatusBadge
                  variant={policiesQuery.data.remediation.enabled ? 'warning' : 'healthy'}
                  label={policiesQuery.data.remediation.enabled ? 'ENABLED' : 'DISABLED (SAFE)'}
                />
              </div>
              <div className="space-y-1 text-[11px] text-zinc-600 dark:text-zinc-300">
                <div>Require Approval: {String(policiesQuery.data.remediation.requireApproval)}</div>
                <div>Allowed Actions: {policiesQuery.data.remediation.allowedActions.join(', ')}</div>
              </div>
            </div>
          </div>
        )
      )}

      {/* Auto-Remediation & Global Kill Switch */}
      {auto && (
        <section className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className="text-xs font-mono uppercase tracking-wider font-semibold">
                Auto-Remediation &amp; Global Kill Switch
              </h2>
              <p className="text-[11px] text-zinc-500 font-mono">
                Bounded rules ({auto.allowedRules.join(', ')}) with cooldown &amp; hourly rate limit.
              </p>
            </div>
            <button
              type="button"
              onClick={() => handleKillSwitch(!auto.killSwitch)}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-mono font-semibold transition-colors ${
                auto.killSwitch
                  ? 'bg-red-600 text-white hover:bg-red-500'
                  : 'border border-red-500/40 text-red-600 dark:text-red-400 hover:bg-red-500/10'
              }`}
            >
              <OctagonAlert className="w-4 h-4" />
              {auto.killSwitch ? 'KILL SWITCH ACTIVE (Click to Release)' : 'Activate Kill Switch'}
            </button>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs font-mono">
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={autoEnabled}
                onChange={(e) => setAutoEnabled(e.target.checked)}
              />
              Enable Auto-Remediation
            </label>
            <div className="space-y-1">
              <span className="text-[11px] text-zinc-500">Cooldown (seconds)</span>
              <input
                type="number"
                min={30}
                max={86400}
                value={cooldown}
                onChange={(e) => setCooldown(Number(e.target.value))}
                className="w-full px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-950"
              />
            </div>
            <div className="space-y-1">
              <span className="text-[11px] text-zinc-500">Max Actions / Hour</span>
              <input
                type="number"
                min={1}
                max={100}
                value={maxPerHour}
                onChange={(e) => setMaxPerHour(Number(e.target.value))}
                className="w-full px-2 py-1 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-950"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-end gap-3">
            <div className="flex-1 min-w-[240px] space-y-1 text-xs font-mono">
              <span className="text-[11px] text-zinc-500">Allowed Namespaces (comma-separated, blank = all non-protected)</span>
              <input
                type="text"
                value={allowedNs}
                onChange={(e) => setAllowedNs(e.target.value)}
                placeholder="default, staging"
                className="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-950"
              />
            </div>
            <button
              type="button"
              disabled={savingAuto}
              onClick={handleSaveAuto}
              className="px-3 py-1.5 rounded-md bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 text-xs font-mono disabled:opacity-50"
            >
              {savingAuto ? 'Saving...' : 'Save Policy'}
            </button>
          </div>
        </section>
      )}

      <section className="space-y-2">
        <h2 className="text-xs font-mono uppercase tracking-wider text-zinc-500">
          RemediationRun Queue
        </h2>
        {remQuery.isLoading ? (
          <LoadingSkeleton rows={3} />
        ) : !remQuery.data || remQuery.data.length === 0 ? (
          <EmptyState
            title="No remediation requests"
            description="RemediationRun requests created from Incident Detail will appear here."
          />
        ) : (
          <div className="space-y-2">
            {remQuery.data.map((rem) => (
              <div
                key={rem.id}
                className="rounded-md border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-3.5 flex flex-wrap items-center justify-between gap-3 text-xs"
              >
                <div className="space-y-1">
                  <div className="flex items-center gap-2 font-mono">
                    <span className="font-medium">{rem.id}</span>
                    <StatusBadge variant="info" label={rem.action} />
                    <StatusBadge variant="neutral" label={rem.phase} />
                  </div>
                  <div className="font-mono text-zinc-500">
                    Target: {rem.targetKind}/{rem.targetName} ({rem.targetNamespace ?? 'cluster'}) — {rem.reason}
                  </div>
                  {rem.message && (
                    <div className="font-mono text-zinc-600 dark:text-zinc-400">
                      {rem.message}
                    </div>
                  )}
                </div>
                {rem.approvalStatus === 'Pending' ? (
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => handleDecision(rem.id, true)}
                      className="px-2.5 py-1 rounded border border-emerald-500/40 text-emerald-700 dark:text-emerald-300 font-mono hover:bg-emerald-500/10"
                    >
                      Approve
                    </button>
                    <button
                      type="button"
                      onClick={() => handleDecision(rem.id, false)}
                      className="px-2.5 py-1 rounded border border-red-500/40 text-red-700 dark:text-red-300 font-mono hover:bg-red-500/10"
                    >
                      Reject
                    </button>
                  </div>
                ) : (
                  <StatusBadge variant="neutral" label={rem.approvalStatus} />
                )}
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  )
}
