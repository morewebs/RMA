// The apps that use RMA through rma-mcp, on this computer and on the account's
// other computers: who they are, who waits for an answer, and giving one.
// Pure; Watcher.jsx says which computers to read and when. docs/mcp-apps.md
// has the rules the daemon keeps.

import { consoleError } from '../../error-copy.js'
import { relativeTime } from '../../relative-time.js'
import { seg } from '../../shape.js'

/** This computer, among the ids of others. */
export const HERE = 'here'
const WAIT_MS = 20_000

const list = (value) => (Array.isArray(value) ? value : [])
const words = (value) => list(value).filter((one) => typeof one === 'string')

/** What `GET /mcp-apps` answered, or an error when it is something else. */
export function readApps(raw) {
  if (!Array.isArray(raw?.permissions) || !Array.isArray(raw?.apps)) {
    throw consoleError('This computer returned a list of apps RMA cannot read.')
  }
  return {
    permissions: raw.permissions.filter((one) => typeof one?.id === 'string' && typeof one.label === 'string'),
    apps: raw.apps.filter((app) => typeof app?.id === 'string' && typeof app.name === 'string').map((app) => ({
      id: app.id,
      name: app.name,
      // Whatever a newer daemon calls it, only "allowed" lets an app in.
      state: ['allowed', 'refused'].includes(app.state) ? app.state : 'waiting',
      asked: words(app.asked),
      granted: words(app.granted),
      lastSeen: Number.isFinite(app.last_seen) ? app.last_seen : null,
    })),
  }
}

/** The computers whose apps this console can answer for. */
export function sourcesOf({ api, apiFor, devices, thisDevice, local }) {
  const machines = list(devices).filter((device) => device?.kind === 'machine')
  const own = machines.find((device) => device.id === thisDevice)
  return [
    ...(local && api?.ready ? [{ id: HERE, name: own?.name ?? null, api }] : []),
    ...machines.filter((device) => device.online === true && !(local && device.id === thisDevice))
      .map((device) => ({ id: device.id, name: device.name || 'An unnamed computer', api: apiFor(device.id) })),
  ]
}

/** Changes when the computers do, and not each time their list is read again. */
export const sourcesKey = (sources) => JSON.stringify(sources.map(({ id, name }) => [id, name]))

/** The switches of one app's dialog: what it asked for, and how each starts. */
export function choicesOf({ app, permissions }) {
  return app.asked.map((id) => ({
    id,
    label: permissions.find((one) => one.id === id)?.label ?? id,
    // Everything it asks for starts on, until there was an answer.
    on: app.state === 'allowed' ? app.granted.includes(id) : true,
  }))
}

export function standing({ app, source }, severalComputers, now = Date.now()) {
  const said = {
    waiting: 'Waiting for your answer',
    refused: 'Not allowed',
    allowed: app.granted.length === app.asked.length
      ? 'Allowed everything it asked for'
      : `Allowed ${app.granted.length} of the ${app.asked.length} things it asked for`,
  }[app.state]
  return [
    said,
    severalComputers ? source.name ?? 'This computer' : null,
    app.lastSeen ? `${app.state === 'allowed' ? 'last used' : 'last asked'} ${relativeTime(app.lastSeen, now)}` : null,
  ].filter(Boolean)
}

export function createConnectedApps() {
  let sources = []
  // Per computer: { permissions, apps, error, old }.
  let answers = new Map()
  // Only the newest read or answer counts, so a slow read never puts back
  // what somebody just changed.
  const turns = new Map()
  let open = null
  let shown
  const listeners = new Set()

  function draw() {
    const known = sources.map((source) => ({ source, answer: answers.get(source.id) }))
    const order = { waiting: 0, allowed: 1, refused: 2 }
    shown = Object.freeze({
      rows: known.flatMap(({ source, answer }) => list(answer?.apps).map((app) => ({
        key: `${source.id}:${app.id}`, source, app, permissions: answer.permissions,
      }))).sort((a, b) => order[a.app.state] - order[b.app.state] || a.app.name.localeCompare(b.app.name)),
      pending: known.some(({ answer }) => !answer),
      several: sources.length > 1 || (sources.length === 1 && sources[0].id !== HERE),
      failed: known.filter(({ answer }) => answer?.error).map(({ source, answer }) => ({ name: source.name, error: answer.error })),
      old: known.filter(({ answer }) => answer?.old).map(({ source }) => source.name),
      open,
    })
    for (const listener of [...listeners]) listener()
  }

  const next = (id) => {
    const turn = (turns.get(id) ?? 0) + 1
    turns.set(id, turn)
    return () => turns.get(id) === turn && sources.some((source) => source.id === id)
  }

  async function read(source) {
    const newest = next(source.id)
    let answer
    try {
      answer = readApps(await source.api.call('GET', '/mcp-apps', null, { timeoutMs: WAIT_MS }))
    } catch (error) {
      answer = [404, 405].includes(error?.status)
        ? { permissions: [], apps: [], old: true }
        : { permissions: [], apps: [], ...answers.get(source.id), error }
    }
    if (!newest()) return
    answers.set(source.id, answer)
    draw()
  }

  /** `all` also asks the computers whose RMA had no such list. */
  const refresh = ({ all = false } = {}) =>
    Promise.all(sources.filter((source) => all || !answers.get(source.id)?.old).map(read))

  /** One answer to one app: resolves once the computer has taken it. */
  async function change({ source, app }, method, body) {
    next(source.id)
    const said = await source.api.call(method, `/mcp-apps/${seg(app.id)}`, body, { timeoutMs: WAIT_MS })
    // A read that began meanwhile may be older than this.
    next(source.id)
    const answer = answers.get(source.id)
    if (answer) {
      const apps = method === 'DELETE'
        ? answer.apps.filter((one) => one.id !== app.id)
        : answer.apps.map((one) => (one.id === app.id ? { ...one, state: said.state, granted: words(said.granted) } : one))
      answers.set(source.id, { ...answer, apps })
      draw()
    }
  }

  draw()
  return {
    snapshot: () => shown,
    subscribe: (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    /** Another set of computers. What is known of those that stay is kept, unless `fresh`. */
    setSources: (to, { fresh = false } = {}) => {
      sources = to
      answers = new Map(fresh ? [] : [...answers].filter(([id]) => to.some((source) => source.id === id)))
      draw()
      return Promise.all(to.filter((source) => !answers.has(source.id)).map(read))
    },
    refresh,
    allow: (row, granted) => change(row, 'PUT', { state: 'allowed', granted }),
    refuse: (row) => change(row, 'PUT', { state: 'refused' }),
    remove: (row) => change(row, 'DELETE', null),
    /** Opens the dialog of one app, by its row's key. */
    ask: (key) => {
      open = shown.rows.find((row) => row.key === key) ?? null
      draw()
    },
    close: () => { open = null; draw() },
  }
}

export const connectedApps = createConnectedApps()
