import type { ErrorRecord } from '../types'

const escapeMdCell = (s: string) => s.replace(/\|/g, '\\|').replace(/[\r\n]+/g, ' ')

export function errorsToMarkdown(errors: ErrorRecord[]): string {
  const lines: string[] = [
    '# KubeGuard System Error Report',
    '',
    `- **Total Active Errors:** ${errors.length}`,
    '',
  ]

  if (errors.length === 0) {
    lines.push('All monitored Kubernetes components are healthy.')
    return lines.join('\n')
  }

  lines.push('## Summary', '')
  lines.push('| Severity | Component | Resource | Namespace | Occurrences | Symptom |')
  lines.push('| :--- | :--- | :--- | :--- | :--- | :--- |')
  for (const err of errors) {
    const ns = err.namespace ?? 'cluster'
    lines.push(
      `| ${err.severity} | ${err.component} | ${escapeMdCell(err.resourceKind)}/${escapeMdCell(err.resourceName)} | ${escapeMdCell(ns)} | ${err.occurrences ?? 1} | ${escapeMdCell(err.symptom)} |`,
    )
  }

  lines.push('', '## Detailed Error Records')
  for (const err of errors) {
    const ns = err.namespace ?? 'cluster'
    lines.push('', `### [${err.severity}] ${err.resourceKind}/${err.resourceName} (${ns})`)
    lines.push(`- **Component:** ${err.component}`)
    lines.push(`- **Timestamp:** \`${err.timestamp}\``)
    if (err.fingerprint) lines.push(`- **Fingerprint:** \`${err.fingerprint}\``)
    if (err.firstSeen) lines.push(`- **First Seen:** \`${err.firstSeen}\``)
    lines.push(`- **Symptom:** ${err.symptom}`)

    if (err.events.length > 0) {
      lines.push('', '**Recent Events:**')
      for (const ev of err.events) {
        lines.push(`- \`${ev.reason}\` (${ev.eventType ?? 'Normal'}): ${ev.message}`)
      }
    }

    if (err.logSnippet) {
      const fence = err.logSnippet.includes('```') ? '````' : '```'
      lines.push('', '**Log Snippet:**', `${fence}text`, err.logSnippet, fence)
    }

    if (err.suggestedCommands.length > 0) {
      lines.push('', '**Suggested Commands:**', '```bash', ...err.suggestedCommands, '```')
    }
  }

  return lines.join('\n')
}

export async function copyTextSafely(text: string): Promise<boolean> {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text)
      return true
    } catch {
      // Fallback below
    }
  }

  try {
    const textarea = document.createElement('textarea')
    textarea.value = text
    textarea.style.position = 'fixed'
    textarea.style.left = '-9999px'
    document.body.appendChild(textarea)
    textarea.focus()
    textarea.select()
    const ok = document.execCommand('copy')
    document.body.removeChild(textarea)
    return ok
  } catch {
    return false
  }
}

export function downloadFile(filename: string, content: string, mimeType = 'text/plain;charset=utf-8'): void {
  const blob = new Blob([content], { type: mimeType })
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = filename
  document.body.appendChild(a)
  a.click()
  document.body.removeChild(a)
  URL.revokeObjectURL(url)
}
