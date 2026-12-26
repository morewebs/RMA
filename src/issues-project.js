// The project the Issues page is about: which ones it can show, the one it
// showed last, and where each one's folder is.

import { projectName } from './projects.js'

export const ISSUES_PROJECT_KEY = 'openremote-issues-project'

const keyOf = (machine, folder) => `${machine ?? ''}|${folder}`

/**
 * Every project with a folder, on every machine given. `sources` is
 * [{ machine, name, projects }], `machine` null for this computer.
 */
export function issueProjects(sources) {
  return (sources ?? []).flatMap(({ machine = null, name, projects }) =>
    (projects ?? []).filter((project) => project?.folders?.[0]).map((project) => ({
      key: keyOf(machine, project.folders[0]),
      id: project.id,
      name: projectName(project),
      folder: project.folders[0],
      machine,
      machineName: name,
    })))
}

/** The project of the most recent chat, else the first one. */
export function defaultIssueProject(choices, sessions, thisDevice = null) {
  const at = (row) => Number(row.last_prompt_at ?? row.updated_at ?? row.created_at) || 0
  for (const row of [...(sessions ?? [])].sort((a, b) => at(b) - at(a))) {
    const machine = row.executor && row.executor !== thisDevice ? row.executor : null
    const found = choices.find((choice) => choice.folder === row.workspace && choice.machine === machine)
    if (found) return found
  }
  return choices[0] ?? null
}

/** `scope` is the machine of a page that shows one machine, else 'all'. */
export function readIssueProject(storage, scope) {
  try {
    return JSON.parse(storage.getItem(ISSUES_PROJECT_KEY) ?? '{}')?.[scope] ?? null
  } catch {
    return null
  }
}

export function rememberIssueProject(storage, scope, key) {
  try {
    const saved = JSON.parse(storage.getItem(ISSUES_PROJECT_KEY) ?? '{}')
    storage.setItem(ISSUES_PROJECT_KEY, JSON.stringify({ ...saved, [scope]: key }))
  } catch {
    /* Storage unavailable: the page still opens on a sensible project. */
  }
}
