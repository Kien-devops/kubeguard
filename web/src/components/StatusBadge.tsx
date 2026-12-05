interface StatusBadgeProps {
  variant: 'critical' | 'warning' | 'healthy' | 'neutral' | 'info'
  label: string
}

const VARIANT_CLASSES: Record<StatusBadgeProps['variant'], string> = {
  critical:
    'border-red-500/40 bg-red-500/10 text-red-700 dark:text-red-300',
  warning:
    'border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300',
  healthy:
    'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300',
  info:
    'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-300',
  neutral:
    'border-zinc-300 dark:border-zinc-700 bg-zinc-100 dark:bg-zinc-800 text-zinc-700 dark:text-zinc-300',
}

export function StatusBadge({ variant, label }: StatusBadgeProps) {
  return (
    <span
      className={`inline-flex items-center px-2 py-0.5 rounded border text-[11px] font-mono font-medium uppercase tracking-wide ${VARIANT_CLASSES[variant]}`}
    >
      {label}
    </span>
  )
}
