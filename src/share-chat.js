// Sharing a chat with a team, from the person's own side: the calls to the
// computer that runs the chat, the team chosen last, and the rules for both.

import { changeProblem, needsUpdate } from './cloud-teams.js'
import { errorCopy } from './error-copy.js'

const route = (chatId) => `/sessions/${encodeURIComponent(chatId)}/share`

const listeners = new Set()
/** A chat was shared, or is not any more. */
export const sharedChatsChanged = () => { for (const fn of listeners) fn() }
export function onSharedChatsChanged(fn) {
  listeners.add(fn)
  return () => listeners.delete(fn)
}

/** The team a chat is shared with: `{ id, team_id, team_name, since, hands }`, or null. `hands` are the people it is handed to. */
export const readShare = (api, chatId, options) => api.call('GET', route(chatId), undefined, options).then((said) => said?.share ?? null)

/** `hands` are the account ids of the people who may answer in it. Null leaves them as they are. */
export async function shareChat(api, chatId, teamId, hands = null) {
  const said = await api.call('POST', route(chatId), { team_id: teamId, ...(hands ? { hands } : {}) })
  sharedChatsChanged()
  return said.share
}

/** The most people one chat is handed to. */
export const MOST_HANDS = 50

/** The people of a team a chat can be handed to: viewers read. Those in `first` lead the list. */
export function handChoices(members, accountId, first = []) {
  const leads = new Set(first)
  return (members ?? []).filter((row) => row.account_id !== accountId && row.role !== 'viewer')
    .sort((a, b) => Number(leads.has(b.account_id)) - Number(leads.has(a.account_id)) || a.email.localeCompare(b.email))
}

/** Who has the chat, in a few words: "sam@x.dev", "sam@x.dev and lee@x.dev", "3 people". */
export function handWords(hands) {
  const names = hands.map(({ email }) => email)
  return names.length > 2 ? `${names.length} people` : names.join(' and ')
}

const handsKey = (accountId) => `openremote.teams.hands.${accountId}`
function allHands(accountId) {
  try {
    const kept = JSON.parse(localStorage.getItem(handsKey(accountId)))
    return kept && typeof kept === 'object' && !Array.isArray(kept) ? kept : {}
  } catch {
    return {}
  }
}
/** The people a chat was handed to the last time it was shared with this team. */
export function lastHands(accountId, teamId) {
  const ids = allHands(accountId)[teamId]
  return Array.isArray(ids) ? ids.filter((id) => typeof id === 'string') : []
}
export function rememberHands(accountId, teamId, ids) {
  try {
    localStorage.setItem(handsKey(accountId), JSON.stringify({ ...allHands(accountId), [teamId]: ids }))
  } catch {
    // The next share starts with nobody ticked.
  }
}

export async function stopSharing(api, chatId) {
  await api.call('DELETE', route(chatId))
  sharedChatsChanged()
}

/** The teams this person may share with. A viewer reads. */
export const sharingTeams = (teams) => (teams ?? []).filter((team) => team.role !== 'viewer' && !team.locked)

const lastKey = (accountId) => `openremote.teams.share.${accountId}`
export function lastTeam(accountId) {
  try {
    return localStorage.getItem(lastKey(accountId))
  } catch {
    return null
  }
}
export function rememberTeam(accountId, teamId) {
  try {
    localStorage.setItem(lastKey(accountId), teamId)
  } catch {
    // The next share starts with the first team.
  }
}

/** The team the question starts with: the one asked for, the one it is shared with, the last one, the first. */
export function startingTeam(teams, { asked = null, shared = null, last = null } = {}) {
  for (const id of [asked, shared, last]) {
    const team = id && teams.find((row) => row.id === id)
    if (team) return team
  }
  return teams[0] ?? null
}

/** Why it could not be shared. `where` is the computer that runs the chat. */
export function shareProblem(error, where) {
  // Its RMA has no such route yet.
  if (error?.status === 404 && !error.code) return `Update RMA on ${where} to share its chats.`
  if (error?.code && !needsUpdate(error)) return error.message
  return error?.code ? changeProblem(error) : errorCopy(error)
}

/** Whether a chat's menu offers sharing it. */
export const mayShare = ({ teams, access, own }) => Boolean(teams && own && (access === 'here' || access === 'remote'))
