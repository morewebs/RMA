import { handWords } from './share-chat.js'
import { isNativeChatId } from './state/native-chats.js'
import { displayWord } from './status-words.js'

export const STATUS_LABEL = {
  starting: 'Starting',
  running: 'Running',
  // The question card's own words, so one waiting chat is not called two things.
  waiting: 'Needs your input',
  stopped: 'Stopped',
  failed: 'Failed',
}

export function statusLine(status) {
  const state = displayWord(status)
  const label = STATUS_LABEL[state]
  return label ? { kind: 'status', state, label } : null
}

export function folderName(path) {
  if (typeof path !== 'string' || !path) return 'Home folder'
  if (/^(?:[a-z]:)?[\\/]+$/i.test(path)) return path
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path
}

export function metaItems(chat, { app, device = null, gitPlace = null, account = null, shared = null, away = false }) {
  return [
    { kind: 'folder', label: folderName(chat.workspace), title: chat.workspace ?? undefined },
    ...(gitPlace ? [{ kind: 'branch', label: gitPlace.branch, title: gitPlace.title }] : []),
    { kind: 'app', label: app, device },
    // What it did last says nothing about a computer nobody can ask.
    away ? { kind: 'status', state: 'stopped', label: 'Offline' }
      : chat.status === 'stopped' && chat.freshAppStart ? null : statusLine(chat.status),
    // Its name arrives last, so it stands last and moves nothing.
    account && { kind: 'account', label: account, title: `App account: ${account}` },
    shared && (shared.hands?.length
      ? { kind: 'shared', label: `${handWords(shared.hands)} can reply`, brief: 'Handed over',
        title: `${shared.hands.map(({ email }) => email).join(', ')} can reply in this chat. Everyone on ${shared.team_name} can read it.` }
      : { kind: 'shared', label: shared.team_name, brief: 'Shared', title: `Everyone on ${shared.team_name} can read this chat` }),
  ].filter(Boolean)
}

export function chatRights(chat, { access, web, paired = false, cloudReady, canRename, canNewTitle, canManageAccount, canPopOut = false, ofBot = false } = {}) {
  const reachable = access === 'here' || access === 'remote'
  // A bot's conversation is the bot's: Bots starts a fresh one instead of
  // filing it away. A chat another App keeps can be hidden here, and no more.
  const kept = !paired && !ofBot
  const own = kept && !isNativeChatId(chat.id)
  return {
    popout: Boolean(canPopOut),
    rename: Boolean(canRename),
    newTitle: own && Boolean(canRename && canNewTitle),
    account: reachable && Boolean(canManageAccount && chat.appAccountId),
    sync: !web && !ofBot && !chat.executor && Boolean(cloudReady),
    move: own,
    share: own,
    archive: kept,
    delete: own,
    machine: !paired && access === 'not-machine',
  }
}

export function notices(chat, rights, { app = 'The App', confirmation, error } = {}) {
  return [
    error && { kind: 'error', text: error },
    chat.status === 'failed' && {
      kind: 'failure', ...failure(chat, app),
    },
    rights.machine && { kind: 'machine', text: 'This device is not set up to run chats for your other devices.' },
    confirmation === 'sync' && rights.sync && {
      kind: 'sync', text: 'Copy this chat, tool output included, to your other devices?', action: 'Sync', cancel: 'Cancel',
    },
  ].filter(Boolean)
}

// The daemon's words for a chat that RMA itself cut off.
const CUT_OFF = {
  'RMA was closed while this chat was working. Send a message to go on.': null,
  'daemon restart': 'RMA restarted while this chat was working. Send a message to go on.',
}

// The daemon's own sentence for an App that ended before a chat could use it:
// how it ended, then the App's last words on the lines after.
const NEVER_READY = /^(.{1,80} could not start: [^\n]+)(?:\n([\s\S]*))?$/

function failure({ lastError: reason, unstarted, timeline = [] }, app) {
  if (Object.hasOwn(CUT_OFF, reason ?? '')) return { text: CUT_OFF[reason] ?? reason, details: '' }
  const [, text, words] = NEVER_READY.exec(reason ?? '') ?? []
  // The reason is what the user needs to put it right, so it is not folded away.
  if (text) return { text, details: failureDetails(words), open: true }
  if (unstarted && !timeline.some(({ kind, role }) => kind === 'message' && role === 'user')) {
    return { text: `${app} could not start.`, details: failureDetails(reason), open: true }
  }
  return { text: 'This chat stopped unexpectedly.', details: failureDetails(reason) }
}

function failureDetails(reason) {
  // The stopped process may leave color codes in its stderr. Keep the
  // diagnostic words, not the terminal formatting.
  return (reason ?? '').replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, '')
    .replace(/^driver: (?:spawn failed: |harness (?:protocol|process io): )?/, '')
    .replace('; its last words: ', '\n').trim()
}
