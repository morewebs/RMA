// What the New chat page opens with. In this order: what the person just asked
// for (a setup, a project's own +), the choices of the draft that waits there,
// the project of the chat they came from, and what new chats start with
// (new-chat-start.js).

import { setupAccount } from './app-accounts.js'
import { composerChatId } from './composer-scope.js'
import { followLeads, projectIndex } from './projects.js'

// A request is made once. Its nonce outlives the page, so coming back to a
// draft does not make it again over what was chosen since.
const answered = new Set()
export const requestAnswered = (request) => Boolean(request?.nonce) && answered.has(request.nonce)
export const answerRequest = (request) => { if (request?.nonce) answered.add(request.nonce) }

/** The request to follow, or null when it was answered and must not repeat. */
export function openRequest(request, { drafted = false, once = false } = {}) {
  return request && !(requestAnswered(request) && (drafted || once)) ? request : null
}

/**
 * The project of the chat that `composer` belongs to, as the sidebar groups it:
 * a worker in a folder of its own counts for its lead's project. Null for a
 * chat outside every project. A project on another computer comes back as its
 * folder, which that computer's own list resolves.
 */
export function chatOrigin({ composer, chats, sessions, projects, thisDevice = null, cloud = false, home = null }) {
  const id = composer ? composerChatId(composer) : null
  const rows = sessions ?? []
  const chat = rows.find((row) => row.id === id) ?? chats?.[id]
  if (!chat) return null
  const target = chat.executor && chat.executor !== thisDevice ? chat.executor : null
  if (target && !cloud) return null
  const index = projectIndex(projects)
  const listed = rows.includes(chat) ? followLeads(rows, index).find((row) => row.id === id) : chat
  const workspace = listed.projectFolder ?? listed.workspace ?? null
  if (!workspace) return null
  const project = target === null || target === home ? index.get(workspace) ?? null : null
  if (project) return { target, projectId: project.id, workspace: null }
  return target ? { target, projectId: null, workspace } : null
}

const NO_SETUP = { model: null, source: null, effort: null, permission: null, fast: false, account: null, accountPick: null }

/**
 * Everything the page starts with. `start` is resolveStart's answer. `pending`
 * is the setup that still has to be checked against its App's lists, `heldFor`
 * the App whose values are already in place, `last` the machine a chat was last
 * started on, for a page nothing else points anywhere, and `dropped` what a draft lost to
 * the switch to Local.
 */
export function openingChoices({
  cloud = false, home = null, last = null, seed = null, shortcut = null, draft = null, origin = null, start = null,
} = {}) {
  // A draft for another computer cannot run in Local, and its project is there.
  const stranded = Boolean(draft?.target && !cloud)
  const dropped = stranded ? ['machine', ...(draft.projectId ? ['project'] : [])] : []
  const held = stranded ? { ...draft, target: null, projectId: null } : draft

  let target = null
  if (cloud) {
    target = seed && Object.hasOwn(seed, 'target') ? seed.target
      : shortcut ? shortcut.target ?? home
        : held ? held.target
          : seed ? home
            : origin ? origin.target : last ?? home
  }
  const place = seed ?? shortcut ? held : held ?? origin
  // A project belongs to one computer.
  const stays = place && (place.target ?? null) === (target ?? null)
  const asked = seed ? seed.projectId ?? null : shortcut?.id ?? null
  const waiting = seed?.workspace ? { workspace: seed.workspace, target: seed.target ?? null }
    : place === origin && origin?.workspace && !shortcut ? { workspace: origin.workspace, target: origin.target } : null
  const projectId = asked ?? (stays && !waiting ? place.projectId : null)

  // A setup that names an App brings that App's words. The draft's are another's.
  const own = held && !seed?.harness ? held : null
  const starts = held || seed?.harness ? null : start
  const set = own ?? starts
  return {
    target,
    projectId,
    workspace: waiting,
    ...NO_SETUP,
    ...(set && {
      model: set.model, source: set.source, effort: set.effort, permission: set.permission,
      fast: set.fast, accountPick: own?.accountPick ?? null,
    }),
    harness: seed?.harness ?? set?.harness ?? start?.harness ?? null,
    account: own ? own.account : setupAccount(seed?.harness ? seed : starts),
    bot: seed ? null : held?.bot ?? null,
    pending: seed?.harness ? seed
      : starts?.harness || starts?.gone
        ? { ...starts, starts: true, projectId: projectId || waiting ? null : starts.projectId } : null,
    heldFor: set?.harness ?? null,
    dropped,
  }
}
