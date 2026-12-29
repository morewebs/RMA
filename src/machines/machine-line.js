// The one sentence a machine's row and page lead with: the thing about it that
// matters most now. Pure, so every state is tested without a daemon.

import { isPhone } from '../cloud.js'
import { attentionForSession } from '../needs-you.js'
import { list, text } from '../shape.js'
import { isActive } from '../status-words.js'

const GB = 1024 ** 3
/** How long an update may keep a machine away before it counts as offline. */
export const UPDATE_AWAY_MS = 3 * 60_000

const SYSTEMS = { linux: 'Linux', macos: 'Mac', windows: 'Windows', android: 'Android', ios: 'iPhone' }

export const systemName = (platform) => SYSTEMS[platform] ?? text(platform)

export const machineName = (device) => text(device?.name).trim() || 'Unnamed machine'

export const isBrowser = (device) => device?.kind === 'web' || device?.platform === 'web'

/** The machines of an account, and the devices that only use them. This computer is a machine to its owner. */
export function splitDevices(devices, thisDevice, { joined = new Set(), here = true } = {}) {
  const rows = list(devices)
  const first = (device) => here && device.id === thisDevice && !isPhone(device) && !isBrowser(device)
  const machines = rows.filter((device) => device.kind === 'machine' || first(device))
  const order = (a, b) => Number(first(b)) - Number(first(a))
    || Number(joined.has(b.id)) - Number(joined.has(a.id))
    || text(a.name).localeCompare(text(b.name))
  return {
    machines: machines.sort(order),
    others: rows.filter((device) => !machines.includes(device)).sort((a, b) =>
      Number(b.id === thisDevice) - Number(a.id === thisDevice) || order(a, b)),
  }
}

/** The chats at work on a machine, those that wait for a person first. */
export function chatsOn(sessions, chats, id, thisDevice) {
  const rows = []
  for (const session of list(sessions)) {
    const runsOn = session.executor ?? thisDevice
    if (runsOn !== id || session.archived) continue
    const live = chats?.[session.id]
    const attention = attentionForSession(session, live)
    if (attention || isActive(live?.status ?? session.status)) rows.push({ session, attention })
  }
  return rows.sort((a, b) => Number(Boolean(b.attention)) - Number(Boolean(a.attention)))
}

const count = (n, one, many) => `${n} ${n === 1 ? one : many}`

/** What a restart puts an end to, "2 chats and 1 terminal", or null. */
export function endsWords(chats, terminals) {
  const parts = [chats > 0 && count(chats, 'chat', 'chats'), terminals > 0 && count(terminals, 'terminal', 'terminals')].filter(Boolean)
  return parts.join(' and ') || null
}

export function size(bytes) {
  const gb = bytes / GB
  return gb >= 10 ? `${Math.round(gb)} GB` : gb >= 1 ? `${Math.round(gb * 10) / 10} GB` : `${Math.max(0, Math.round(gb * 1024))} MB`
}

export function diskLow(disk) {
  if (!(disk?.total > 0) || !(disk.free >= 0)) return false
  return disk.free < 5 * GB || (disk.free / disk.total < 0.05 && disk.free < 20 * GB)
}

/** "14:20" today, "Sunday 14:20" this week, else the date. */
export function sinceWords(seconds, now = Date.now()) {
  const when = new Date(seconds * 1000)
  const time = when.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  if (when.toDateString() === new Date(now).toDateString()) return time
  if (now - when < 6 * 86_400_000) return `${when.toLocaleDateString([], { weekday: 'long' })} ${time}`
  return when.toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' })
}

export const isUpdating = (status) => ['downloading', 'restarting'].includes(status?.update?.state)

/** The release a machine can move to from here, or null. */
export function updateFor(device, entry) {
  const status = entry?.status
  if (!device?.online || status?.updates !== 'here') return null
  if (!status.latest || status.latest === status.release) return null
  if (isUpdating(status) || status.update?.state === 'waiting') return null
  return status.latest
}

/** Whether it takes a release by itself once no chat works on it. */
export const updatesLater = (device, entry) => Boolean(device?.online && entry?.status?.update?.state === 'waiting')

function failedWords({ version, reason, back_on: back }, release) {
  if (reason === 'download') return `${version} could not be downloaded, so it stays on ${release}`
  if (reason === 'check') return `${version} was not signed by RMA, so it stays on ${release}`
  if (reason === 'space') return `Not enough disk space for ${version}, so it stays on ${release}`
  return `${version} did not start, so it is back on ${back ?? release}`
}

const say = (tone, words, kind) => ({ tone, text: words, kind })

/**
 * `entry` is what the machine answered (use-machines.js), `chats` the rows of
 * chatsOn(), and `kept` whether this computer runs RMA with its window closed.
 */
export function machineLine({ device, entry = null, chats = [], here = false, kept = null, now = Date.now() }) {
  const status = entry?.status ?? null
  const update = status?.update
  if (device.problem === 'key_changed') return say('bad', 'Its key changed, so nothing connects to it', 'key')
  if (!here && !device.online) {
    if (isUpdating(status) && now - entry.at < UPDATE_AWAY_MS) return say('quiet', `Restarting on ${update.version}`, 'updating')
    const since = device.last_seen_at ? `Offline since ${sinceWords(device.last_seen_at, now)}` : 'Offline'
    return say('away', device.platform === 'macos' ? `${since}. It may be asleep` : since, 'offline')
  }
  if (update?.state === 'downloading') return say('quiet', `Updating to ${update.version}`, 'updating')
  if (update?.state === 'restarting') return say('quiet', `Restarting on ${update.version}`, 'updating')
  if (update?.state === 'failed') return say('bad', failedWords(update, status.release), 'update-failed')
  if (diskLow(status?.disk)) return say('bad', `Disk almost full, ${size(status.disk.free)} left`, 'disk')
  const waiting = chats.filter((row) => row.attention).length
  const working = chats.length - waiting
  if (waiting) return say('attention', count(waiting, 'chat needs you', 'chats need you'), 'waiting')
  if (update?.state === 'waiting') return say('quiet', `Updates to ${update.version} when its chats finish`, 'updating')
  if (working) return say('live', count(working, 'chat working', 'chats working'), 'working')
  if (status?.pressure === 'memory') return say('attention', 'Memory almost full', 'pressure')
  if (status?.pressure === 'processor') return say('attention', 'Processor fully used', 'pressure')
  if (here && device.kind !== 'machine') return say('away', 'Not used by your other devices', 'alone')
  if (here && kept === false) return say('quiet', 'Used only while RMA is open', 'open-only')
  if (entry?.state === 'old' || (status?.updates === 'hand' && status.latest)) return say('quiet', 'Needs one update by hand', 'old')
  return say('quiet', 'Ready', 'ready')
}

const RISKS = {
  sleep: 'It goes to sleep when nobody uses it. Turn that off in its power settings.',
  login: {
    macos: 'After a restart, RMA starts when somebody logs in on this Mac.',
    windows: 'After a restart, RMA starts when somebody signs in to Windows.',
    linux: 'After a restart, RMA starts when somebody logs in.',
  },
  filevault: 'After a restart, FileVault waits for a password before RMA can start.',
}

/** What would take a machine offline, in sentences that say what to do. */
export function riskLines(status) {
  return list(status?.risks).map((risk) => {
    const words = RISKS[risk]
    return typeof words === 'object' ? words[status.system] ?? words.linux : words
  }).filter(Boolean)
}

/** How to bring a machine back, for the page of one that is offline. */
export function offlineHelp(platform) {
  if (platform === 'macos') return 'Wake the Mac and log in. If it stays offline, check its internet connection.'
  if (platform === 'windows') return 'Check that it is on and has internet. If it is, sign in to Windows once so RMA can start.'
  return 'Check that it is on and has internet. If it is, restart RMA there:'
}

export const LINUX_RESTART = 'systemctl --user restart openremote'

// Installing again without a code updates RMA and keeps the machine's place.
const INSTALL = {
  linux: 'curl -fsSL https://rma.sh/install.sh | sh',
  macos: 'curl -fsSL https://rma.sh/install.sh | sh',
  windows: 'irm https://rma.sh/install.ps1 | iex',
}
export const handUpdate = (platform) => INSTALL[platform] ?? INSTALL.linux

/** The same one-time code for PowerShell, or null for a command this console cannot read. */
export function windowsCommand(command) {
  const code = /(?:^|\s)(mwe_[A-Za-z0-9_-]+)\s*$/.exec(text(command))?.[1]
  return code ? `$env:RMA_CODE='${code}'; irm https://rma.sh/install.ps1 | iex` : null
}
