import { formatCount, formatDuration } from '../../recap-summary.js'

export function createRecapClient(api) {
  return {
    async history(since, signal) {
      const result = await api.call('GET', `/recap/history?since=${since}`, null, { signal })
      if (!Array.isArray(result?.turns) || !Array.isArray(result?.decisions) || typeof result?.prefs?.enabled !== 'boolean') {
        throw new Error('The background service returned an invalid weekly history')
      }
      return result
    },
    setEnabled(enabled) {
      return api.call('PUT', '/recap/prefs', { enabled })
    },
    clear() {
      return api.call('DELETE', '/recap/history')
    },
  }
}

export function recapReadout(summary, hideProjects) {
  const counts = [
    ['Active time', formatDuration(summary.totalMinutes)],
    ['Turns', formatCount(summary.turnCount)],
    ['Files changed', formatCount(summary.filesChanged)],
  ]
  if (summary.linesAdded || summary.linesRemoved) {
    counts.push(['Lines changed', `+${formatCount(summary.linesAdded)} / −${formatCount(summary.linesRemoved)}`])
  }
  if (summary.commandsRun) counts.push(['Commands', formatCount(summary.commandsRun)])

  const details = []
  if (summary.topApp) details.push(['Top App', summary.topApp])
  if (summary.topProject && !hideProjects) details.push(['Top project', summary.topProject])
  if (summary.busiestDay) details.push(['Busiest day', summary.busiestDay])
  if (summary.longestTurnMinutes > 1) details.push(['Longest turn', formatDuration(summary.longestTurnMinutes)])
  if (summary.permissionsAllowed || summary.permissionsDenied) {
    details.push(['Approvals', `${formatCount(summary.permissionsAllowed)} allowed, ${formatCount(summary.permissionsDenied)} denied`])
  }
  if (summary.questions) details.push(['Questions', formatCount(summary.questions)])
  return { counts, details }
}
