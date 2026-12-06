import { useQuery } from '@tanstack/react-query'
import { approveRemediation, fetchPolicies, fetchRemediations } from '../../api/client'
import { EmptyState, LoadingSkeleton } from '../../components/Skeleton'
import { StatusBadge } from '../../components/StatusBadge'
import { useToast } from '../../components/ToastProvider'

export function PoliciesPage() {
  const { pushToast } = useToast()

  const policiesQuery = useQuery({
    queryKey: ['policies'],
    queryFn: fetchPolicies,
  })

  const remQuery = useQuery({
    queryKey: ['remediations'],
    queryFn: fetchRemediations,
    refetchInterval: 10_000,
  })

  const handleDecision = async (id: string, approve: boolean) => {
    try {
      const updated = await approveRemediation(id, approve, 'ui-operator')
      pushToast(`Remediation ${updated.id}: ${updated.phase}`, 'info')
      remQuery.refetch()
    } catch (err) {
      pushToast(err instanceof Error ? err.message : 'Action blocked', 'error')
    }
  }

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-base font-semibold tracking-tight">Remediation Policies &amp; Approvals</h1>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">
          Automated mutations are disabled by default and require explicit approval policy.
        </p>
      </div>

      {policiesQuery.isLoading ? (
        <LoadingSkeleton rows={2} />
      ) : (
        policiesQuery.data && (
          <div className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-4 space-y-2 text-xs font-mono">
            <div className="flex items-center gap-2">
              <span>Execution Enabled:</span>
              <StatusBadge
                variant={policiesQuery.data.remediation.enabled ? 'warning' : 'healthy'}
                label={policiesQuery.data.remediation.enabled ? 'ENABLED' : 'DISABLED (SAFE)'}
              />
            </div>
            <div>
              Require Approval: {String(policiesQuery.data.remediation.requireApproval)}
            </div>
            <div>
              Allowed Actions: {policiesQuery.data.remediation.allowedActions.join(', ')}
            </div>
          </div>
        )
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
                className="rounded border border-zinc-200 dark:border-zinc-800 bg-white dark:bg-zinc-900/60 p-3.5 flex flex-wrap items-center justify-between gap-3 text-xs"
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
