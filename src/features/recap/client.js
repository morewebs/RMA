import { t } from '../../i18n/index.js'
import { formatCount, formatDuration } from '../../recap-summary.js'

export function createRecapClient(api) {
  return {
    async history(since, signal) {
      const result = await api.call('GET', `/recap/history?since=${since}`, null, { signal })
      if (!Array.isArray(result?.turns) || !Array.isArray(result?.decisions) || typeof result?.prefs?.enabled !== 'boolean') {
        throw new Error(t('The background service returned an invalid weekly history'))
      }
      return result
    },
    setEnabled(enabled) {
      return api.call('PUT', '/recap/prefs', { enabled })
    },
    setHideProjects(hide) {
      return api.call('PUT', '/recap/prefs', { hide_projects: hide })
    },
    clear() {
      return api.call('DELETE', '/recap/history')
    },
  }
}

export function recapReadout(summary, hideProjects) {
  const counts = [
    [t('Active time'), formatDuration(summary.totalMinutes)],
    [t('Turns'), formatCount(summary.turnCount)],
    [t('Files changed'), formatCount(summary.filesChanged)],
  ]
  if (summary.linesAdded || summary.linesRemoved) {
    counts.push([t('Lines changed'), `+${formatCount(summary.linesAdded)} / −${formatCount(summary.linesRemoved)}`])
  }
  if (summary.commandsRun) counts.push([t('Commands'), formatCount(summary.commandsRun)])

  const details = []
  if (summary.topApp) details.push([t('Top App'), summary.topApp])
  if (summary.topProject && !hideProjects) details.push([t('Top project'), summary.topProject])
  if (summary.busiestDay) details.push([t('Busiest day'), summary.busiestDay])
  if (summary.longestTurnMinutes > 1) details.push([t('Longest turn'), formatDuration(summary.longestTurnMinutes)])
  if (summary.permissionsAllowed || summary.permissionsDenied) {
    details.push([t('Approvals'), t('{a} allowed, {d} denied', { a: formatCount(summary.permissionsAllowed), d: formatCount(summary.permissionsDenied) })])
  }
  if (summary.questions) details.push([t('Questions'), formatCount(summary.questions)])
  return { counts, details }
}
