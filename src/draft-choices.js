// What an unsent New chat draft is set to: its project, computer, App, model,
// effort, permission and account. Kept beside the draft's text, in the same
// store, so both last through a reload and leave together.

import { composerDrafts } from './composer-drafts.js'

const slot = (key) => `${key}#choices`
const word = (value) => (typeof value === 'string' && value ? value : null)

/** A stored record, repaired, or null when it holds none. */
export function readChoices(stored) {
  let raw
  try { raw = JSON.parse(stored) } catch { return null }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  const { account, accountPick, bot } = raw
  return {
    target: word(raw.target),
    projectId: word(raw.projectId),
    harness: word(raw.harness),
    model: word(raw.model),
    source: word(raw.source),
    effort: word(raw.effort),
    permission: word(raw.permission),
    fast: raw.fast === true,
    account: word(account?.id) && word(account.harness)
      ? { harness: account.harness, id: account.id, device: word(account.device) } : null,
    accountPick: word(accountPick?.id) && word(accountPick.key) ? { key: accountPick.key, id: accountPick.id } : null,
    bot: word(bot?.id) ? bot : null,
  }
}

/**
 * The App a draft is for. One that is not there now stays wanted, unless
 * something was chosen on the App shown in its place.
 */
export function draftApp({ wanted = null, shown = null, chosen = false }) {
  return (chosen ? shown : wanted) ?? wanted ?? shown
}

export function createDraftChoices(drafts) {
  const write = (key, choices) => drafts.write(slot(key), choices ? JSON.stringify(choices) : '')
  return {
    read: (key) => readChoices(drafts.read(slot(key))),
    write,
    /** The draft's message was sent, and its text taken away. Words typed meanwhile are a draft still. */
    sent: (key) => { if (drafts.read(key) === '') write(key, null) },
  }
}

export const draftChoices = createDraftChoices(composerDrafts)
