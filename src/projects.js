// Projects: the pure helpers every surface shares. A project is its
// folders - the name is the folder's basename, never stored, so the disk
// stays the only place it lives.

import { workspaceName } from './state/reducer.js'
import { isAttentionRow } from './needs-you.js'
import { canonical } from './status-words.js'

/** A project's name: its first folder's basename. */
export function projectName(project) {
  const folder = project?.folders?.[0]
  return folder ? workspaceName(folder) : 'project'
}

/**
 * A project with no folder behind it: the registration survived, the folder it named does
 * not. The sidebar draws it as its own case rather than as a live project called
 * "project", because there is nothing there to unregister and its chats have already
 * fallen back to the flat list.
 */
export function folderless(project) {
  return !(project?.folders ?? []).length
}

/**
 * The names two or more projects share. A name is a folder's basename, so `/work/app` and
 * `/home/app` both read "app": without the folder, a head, its Remove row and its New-chat
 * label are indistinguishable.
 */
export function duplicatedNames(projects) {
  const counts = new Map()
  for (const project of projects ?? []) {
    const name = projectName(project)
    counts.set(name, (counts.get(name) ?? 0) + 1)
  }
  return new Set([...counts.entries()].filter(([, count]) => count > 1).map(([name]) => name))
}

/**
 * Group chats by project: a chat belongs to the project whose folders
 * contain its workspace. Chats with no workspace, or one no project
 * holds, belong to none - they render in the flat Chats section.
 */
export function projectFor(projects, workspace) {
  if (!workspace) return null
  return (projects ?? []).find((p) => (p.folders ?? []).includes(workspace)) ?? null
}

/**
 * The sidebar's sections: registered projects (each with the chats that ran
 * in its folders), then the flat chats - every chat that belongs to no
 * project, in one list.
 *
 * Every registered project comes back, including one with no chats: the first
 * thing a new user does is register a folder, and a project that is missing
 * from the list until a chat exists in it reads as an action the app dropped.
 * The caller draws the zero and says the project has no chats yet.
 */
/// Where each project's folders point, built once per `projects` change.
/// The sidebar groups on every beat, and a scan of every project per row made
/// that cost chats x projects x folders: the wrong way round for a list that
/// grows. First project wins, the same rule `projectFor` has.
export function projectIndex(projects) {
  const byFolder = new Map()
  for (const project of projects ?? []) {
    for (const folder of project.folders ?? []) {
      const key = folderKey(folder, project.projectMachine)
      if (!byFolder.has(key)) byFolder.set(key, project)
    }
  }
  return byFolder
}

// Cloud project paths are meaningful only on the machine that owns them.
function folderKey(folder, machine) {
  return folder && machine ? JSON.stringify([machine, folder]) : folder
}

/**
 * The folder a row is grouped by: its lead's when it follows one (`followLeads`), otherwise
 * the folder it runs in.
 */
export function projectWorkspace(row) {
  return folderKey(row.projectFolder ?? row.workspace, row.leadMachine === undefined ? row.projectMachine : row.leadMachine)
}

/**
 * The rows with every worker placed in its lead's project.
 *
 * A worker that works in its own worktree runs in a folder no project lists, so by its
 * folder alone it falls into the flat list while the chat that started it sits in a
 * project. Such a row comes back with `projectFolder`, its lead's folder, which is what
 * every grouping reads through `projectWorkspace`. Its `workspace` stays the folder it
 * really runs in.
 *
 * A worker on another machine than its lead's follows it too. It comes back with
 * `leadMachine` as well, the machine that project is on (null: this one), while its
 * `projectMachine` stays where it runs.
 *
 * A worker whose own folder is a project keeps it. One whose lead is in no project, or is
 * not on the list, has nothing to follow. A list with nothing to place comes back as it
 * was given.
 */
export function followLeads(rows, index) {
  const list = rows ?? []
  if (!index?.size || !list.some((row) => row?.parent)) return list
  const byId = new Map(list.map((row) => [row.id, row]))
  const machineOf = (row) => row.projectMachine ?? null
  const inProject = ({ folder, machine }) => Boolean(folder) && index.has(folderKey(folder, machine))
  const placed = new Map()
  // `above` holds the rows already walked, so a loop in the links ends where it closes.
  const placeOf = (row, above) => {
    if (placed.has(row.id)) return placed.get(row.id)
    let place = { folder: row.workspace ?? null, machine: machineOf(row) }
    const lead = inProject(place) ? null : byId.get(row.parent)
    if (lead && !above.has(lead.id)) {
      const leads = placeOf(lead, new Set(above).add(lead.id))
      if (inProject(leads)) place = leads
    }
    placed.set(row.id, place)
    return place
  }
  let moved = false
  const out = list.map((row) => {
    if (!row?.parent) return row
    const { folder, machine } = placeOf(row, new Set([row.id]))
    if (folder === (row.workspace ?? null) && machine === machineOf(row)) return row
    moved = true
    return machine === machineOf(row)
      ? { ...row, projectFolder: folder }
      : { ...row, projectFolder: folder, leadMachine: machine }
  })
  return moved ? out : list
}

/// The projects that hold an unread chat, in one pass over `rows`. Counting
/// after grouping re-walked every group, which is the same quadratic in a
/// different place.
export function unreadProjects(rows, unread, index) {
  const hot = new Set()
  if (!unread || unread.size === 0) return hot
  for (const row of rows ?? []) {
    if (!unread.has(row.id)) continue
    const project = index?.get(projectWorkspace(row)) ?? null
    if (project) hot.add(project.id)
  }
  return hot
}

export function sections(projects, rows, index = null) {
  const byProject = new Map((projects ?? []).map((p) => [p.id, { project: p, items: [] }]))
  const byFolder = index ?? projectIndex(projects)
  const flat = []
  for (const row of rows ?? []) {
    const project = byFolder.get(projectWorkspace(row)) ?? null
    if (project && byProject.has(project.id)) byProject.get(project.id).items.push(row)
    else flat.push(row)
  }
  return {
    projects: [...byProject.values()],
    flat,
  }
}

/**
 * How many of a project's chats are waiting, in one pass over the waiting rows.
 *
 * The rows are the ones Needs you is drawn from, against the same project
 * index, so what a folded head says and what the dock lists are the same chats.
 *
 * The predicate is the row's own attention rule, including reachability.
 */
export function waitingProjects(rows, index) {
  const counts = new Map()
  for (const row of rows ?? []) {
    if (!isAttentionRow(row)) continue
    const project = index?.get(projectWorkspace(row)) ?? null
    if (!project) continue
    counts.set(project.id, (counts.get(project.id) ?? 0) + 1)
  }
  return counts
}

/**
 * What a folded project says of the chats it hides, or null when there is
 * nothing to say: a list of `{ kind, text }` parts, the most pressing state
 * first after the count. The head draws the count as a number and the first
 * state as its mark, and says the whole line in its tooltip.
 *
 * An open project says nothing: its rows are on screen, each with its own mark.
 * An empty one says nothing either, so it looks like any other project.
 */
export function projectLine({ chats = 0, waiting = 0, failed = 0, running = 0 } = {}, { collapsed = false } = {}) {
  if (!collapsed) return null
  const parts = []
  if (chats > 0) parts.push({ kind: 'chats', text: `${chats} ${chats === 1 ? 'chat' : 'chats'}` })
  if (waiting > 0) parts.push({ kind: 'waiting', text: `${waiting} waiting` })
  if (failed > 0) parts.push({ kind: 'failed', text: `${failed} failed` })
  if (running > 0) parts.push({ kind: 'running', text: `${running} running` })
  return parts.length ? parts : null
}

/**
 * How many of `rows` failed and how many are running (starting or working),
 * for a folded project's head. Either status vocabulary counts the same. A
 * copy whose device is away is skipped: its last status is stale. Waiting
 * chats are not counted here: the head counts them with `waitingProjects`.
 */
export function heldStates(rows) {
  let failed = 0
  let running = 0
  for (const row of rows ?? []) {
    if (!row || row.offline) continue
    const word = canonical(row.status)
    if (word === 'failed') failed += 1
    else if (word === 'starting' || word === 'working') running += 1
  }
  return { failed, running }
}
