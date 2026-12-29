// The web console's state, in the shape the desktop console's own views read.
//
// A browser has no local daemon and no harnesses. Its compute is the selected
// machine on the account, reached through the encrypted peer link. This
// provider implements the full ConsoleProvider public surface against that
// machine (plus direct Cloud gateway calls for device management), while
// keeping QR-paired guest sessions scoped to what the guest link allows.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { ConsoleContext, useConsole } from '../state/console.jsx'
import { createMadeChats, withLate } from '../state/made-chats.js'
import {
  chatFromSession,
  firstPromptText,
  foldEvents,
  mergeSessionIntoChat,
  rowFromSession,
  titleFrom,
} from '../state/reducer.js'
import { loadArchived, movedChats, saveArchived, withArchived, withMoved } from '../archive.js'
import { descendantsOf } from '../team.js'
import { chatClient, stopTree as stopTreeOn } from '../stop-tree.js'
import { answeredAsk, archiveTeam, deleteTeam, settledAsk, teardownFailure } from '../team-teardown.js'
import { errorCopy } from '../error-copy.js'
import { createChatPageCache } from './chat-page-cache.js'
import { advanceCursor, createPairedRange, createSummarySources, foldPage, lastPrompt, mergeSyncedSummaries, refreshedSession, staleSummaryRows, syncedSession } from './sync-view.js'
import { READS_AT_ONCE, SETTLE_MS, createListGate, detailQueue, listedChats } from './chat-details.js'
import { loadPins } from '../sidebar-list.js'
import { offlineWebApi, webApi } from './webapi.js'
import { browserDeviceName } from './peer.js'
import { accountFetch, accountTokens } from './account-session.js'
import { staleWatch, startPolling } from './poll.js'
import { outdates } from './presence.js'
import { firstMessageDelivery } from '../first-message.js'
import { useConnections } from '../models/use-connections.js'
import { relayAppSignIn } from '../app-signin.js'
import { useTitling } from '../use-titling.js'
import { machineProjectsChanged } from '../use-machine-projects.js'
import { waitingMessages } from '../waiting-messages.js'
import { workspaceMachine, workspaceSummaries } from './workspace-route.js'

const NO_PLUGINS = { builtin: [], installed: [], found: [], global_pending: [] }
const EMPTY_CATALOG = { entries: [] }
const NOOP = async () => {}
// How many of the newest chats are read ahead, so that they open at once.
const READ_AHEAD = 12
const UNAVAILABLE = async () => {
  throw new Error('That action is not available from a paired browser session.')
}

const machineList = (devices) =>
  (Array.isArray(devices) ? devices : []).filter((device) => device?.kind === 'machine')

async function readGatewayError(response) {
  const text = await response.text().catch(() => '')
  try {
    const parsed = text ? JSON.parse(text) : null
    if (parsed?.error) return String(parsed.error)
    if (parsed?.message) return String(parsed.message)
  } catch {
    /* plain text body */
  }
  return text.trim() || `Your account answered ${response.status}.`
}

export function WebConsoleProvider({
  peer,
  tokens,
  target,
  initialMachineId = null,
  deviceScope = null,
  pairedMachine = null,
  onSignOut,
  children,
}) {
  const apiBase = target?.api
  const issuer = target?.issuer
  const access = tokens?.access
  const [connection, setConnection] = useState({ state: 'connected' })
  const [devices, setDevices] = useState([])
  const [devicesAnswered, setDevicesAnswered] = useState(false)
  const [cloud, setCloud] = useState({ state: 'online', account: null, device: null })
  const [thisDevice, setThisDevice] = useState(null)
  const [sessions, setSessions] = useState([])
  const [sessionsAnswered, setSessionsAnswered] = useState(false)
  const [summariesError, setSummariesError] = useState(null)
  const [missingSources, setMissingSources] = useState(0)
  const [chats, setChats] = useState({})
  const [archived, setArchived] = useState(() => (pairedMachine ? new Set() : loadArchived()))
  const moved = movedChats(sessions)
  const unlisted = useMemo(() => withMoved(archived, moved), [archived, moved])
  const [teamAsk, setTeamAsk] = useState(null)
  const [capabilities, setCapabilities] = useState(null)
  const [capabilitiesByDevice, setCapabilitiesByDevice] = useState({})
  const [modelsByHarness, setModelsByHarness] = useState({})
  const [endpointsByHarness, setEndpointsByHarness] = useState({})
  const [machines, setMachines] = useState([])
  const [machinesAnswered, setMachinesAnswered] = useState(Boolean(pairedMachine))
  const [projects, setProjects] = useState([])
  const [projectsAnswered, setProjectsAnswered] = useState(false)
  // Whose list `projects` is: another computer's stays until the new one answers.
  const [projectsMachine, setProjectsMachine] = useState(null)
  const [plugins, setPlugins] = useState(NO_PLUGINS)
  const [marketplaces, setMarketplaces] = useState([])
  const [catalog, setCatalog] = useState(EMPTY_CATALOG)
  const [pluginCatalogPending, setPluginCatalogPending] = useState(false)
  const [pluginsError, setPluginsError] = useState(null)
  const [marketplacesError, setMarketplacesError] = useState(null)
  const [mcpServers, setMcpServers] = useState([])
  const [mcpServersAnswered, setMcpServersAnswered] = useState(Boolean(pairedMachine))
  const [automations, setAutomations] = useState([])
  const [automationsAnswered, setAutomationsAnswered] = useState(Boolean(pairedMachine))
  const [automationsError, setAutomationsError] = useState(false)
  const [machineId, setMachineId] = useState(initialMachineId)
  const [watched, setWatched] = useState([])
  const [machineLoading, setMachineLoading] = useState(Boolean(initialMachineId))
  const [machineError, setMachineError] = useState(null)
  const [machineAttempt, setMachineAttempt] = useState(0)
  const retryMachine = useCallback(() => setMachineAttempt((value) => value + 1), [])
  const [chatLoads, setChatLoads] = useState({})
  // The open chats that stopped getting answers, by id.
  const [reconnecting, setReconnecting] = useState({})
  const [readSummaries] = useState(() => createSummarySources())
  const capsInFlight = useRef(new Map())
  const initialMachineChecked = useRef(Boolean(pairedMachine))

  const alive = useRef(true)
  const hydrated = useRef(new Map())
  // How far into each hydrated chat's log its row has been folded, so a row
  // whose log moved on is read from there rather than from the start, and
  // when each row's log was last read for it, so a busy one is not read on
  // every poll.
  const foldedSeq = useRef(new Map())
  const rowReadAt = useRef(new Map())
  const chatPages = useMemo(createChatPageCache, [peer, pairedMachine])
  const pairedRange = useMemo(createPairedRange, [peer, pairedMachine])
  const cursors = useRef(new Map())
  const chatPolls = useRef(new Map())
  const staleChats = useRef(new Set())
  const summaryInFlight = useRef(false)
  const madeChats = useRef(null)
  madeChats.current ??= createMadeChats()
  const warmInFlight = useRef(false)
  // Which chats the list shows, and the logs being read to name the others.
  const [gate] = useState(createListGate)
  const [lateChats, setLateChats] = useState(() => new Set())
  const listRound = useRef(null)
  const readingDetails = useRef(new Set())
  const readAhead = useRef(null)
  const projectsHere = useRef(false)
  projectsHere.current = projectsAnswered
  const devicesRef = useRef(devices)
  devicesRef.current = devices
  const chatsRef = useRef(chats)
  chatsRef.current = chats
  const archivedRef = useRef(archived)
  archivedRef.current = archived
  const sessionsRef = useRef(sessions)
  sessionsRef.current = sessions
  const machineRef = useRef(machineId)
  machineRef.current = machineId
  const capsRef = useRef(capabilitiesByDevice)
  capsRef.current = capabilitiesByDevice
  const thisDeviceRef = useRef(thisDevice)
  thisDeviceRef.current = thisDevice
  const scopedDevice = workspaceMachine(devices, deviceScope)
  const scopeUsable = !deviceScope || Boolean(scopedDevice?.online)

  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])

  const apiFor = useCallback(
    (deviceId) => {
      const targetId = deviceId ?? machineRef.current
      if (deviceScope && (!scopeUsable || targetId !== deviceScope)) return offlineWebApi()
      if (!peer || typeof peer.fetchFor !== 'function' || !targetId) return offlineWebApi(peer)
      return webApi(peer, targetId, { locked: Boolean(deviceScope) })
    },
    [peer, deviceScope, scopeUsable],
  )

  const api = useMemo(() => apiFor(machineId), [apiFor, machineId])

  // `source` is another computer to ask, one that holds a copy of the chat.
  const readChatPage = useCallback((executor, id, from, { warm = false, signal = null, source = executor } = {}) => {
    const read = (seq) => apiFor(source).call(
      'GET', `/sync/sessions/${encodeURIComponent(id)}/events?from=${seq}`, null, { timeoutMs: 20000, signal: from === 0 ? null : signal },
    )
    const load = () => (pairedMachine ? pairedRange(read, from) : read(from))
    return from === 0 ? chatPages.read(executor, id, load, { warm }) : load()
  }, [apiFor, chatPages, pairedMachine, pairedRange])

  // A page of a hydrated row's log, folded into its row: the events past the
  // last one it took, when they follow on from it. Both the summary poll and
  // an open chat's own poll read pages, and either may land first, so each
  // folds only what the row has not taken yet.
  const foldIntoRow = useCallback((row, events) => {
    const before = hydrated.current.get(row.id)
    if (!before || before.executor !== row.executor) return
    const fold = foldPage(before, row, events, foldedSeq.current.get(row.id) ?? -1)
    if (!fold) return
    hydrated.current.set(row.id, fold.session)
    foldedSeq.current.set(row.id, fold.folded)
    const session = fold.session
    setSessions((current) => current.map((item) =>
      item.id === row.id && item.executor === row.executor
        ? { ...item, ...session, ...lastPrompt(item, session), head: Math.max(item.head ?? 0, session.head ?? 0), updated_at: Math.max(item.updated_at, session.updated_at), title: session.title ?? item.title }
        : item,
    ))
  }, [])

  // The browser takes its seat in the account once. The id is what the
  // desktop's `thisDevice` means: a device of the account, never a machine.
  useEffect(() => {
    if (pairedMachine) return undefined
    let cancelled = false
    ;(async () => {
      try {
        const account = await accountTokens({ api: apiBase, issuer })
        const me = await peer.ensureDevice({
          api: apiBase,
          accessToken: account.access,
          name: browserDeviceName(),
        })
        if (cancelled || !alive.current) return
        setThisDevice(me?.id ?? null)
        setCloud((current) => ({
          ...current,
          device: { id: me?.id ?? null, name: me?.name ?? 'RMA Web' },
        }))
      } catch (err) {
        if (!cancelled && alive.current) {
          setConnection({
            state: 'error',
            error: err?.message ?? 'The web link could not open.',
          })
        }
      }
    })()
    return () => {
      cancelled = true
    }
  }, [peer, apiBase, issuer, access, pairedMachine])

  // The account's devices come from the gateway, with the account tokens.
  // Keep WebPeer's device key table in sync whenever the list refreshes.
  const refreshDevices = useCallback(async () => {
    if (pairedMachine) {
      setDevices([pairedMachine])
      setDevicesAnswered(true)
      return
    }
    if (!apiBase || !access) return
    try {
      const response = await accountFetch({ api: apiBase, issuer }, '/devices')
      if (!response.ok) throw new Error(`Your account answered ${response.status}.`)
      const payload = await response.json().catch(() => null)
      if (!alive.current) return
      const rows = Array.isArray(payload?.devices) ? payload.devices : []
      peer?.knowDevices?.(rows)
      setDevices(rows)
      setDevicesAnswered(true)
      setConnection({ state: 'connected' })
      setCloud((current) => ({
        ...current,
        state: 'online',
        account: payload?.account ?? current.account,
      }))
      const accountMachines = machineList(rows)
      if (deviceScope) {
        const chosen = workspaceMachine(rows, deviceScope)
        setMachineId(chosen?.online ? chosen.id : null)
        return
      }
      const firstOnline = accountMachines.find((device) => device.online) ?? null
      if (!initialMachineChecked.current) {
        initialMachineChecked.current = true
        const current = accountMachines.find((device) => device.id === machineRef.current)
        if (!current || !current.online) {
          if (firstOnline) {
            setMachineId(firstOnline.id)
          } else if (machineRef.current) {
            setMachineId(null)
            setMachineLoading(false)
            setMachineError(null)
          }
        }
      } else if (!machineRef.current && firstOnline) {
        setMachineId(firstOnline.id)
      }
    } catch (err) {
      if (!alive.current) return
      setConnection({
        state: 'error',
        error: err?.message ?? 'Your account could not be reached.',
      })
      throw err
    }
  }, [apiBase, issuer, access, pairedMachine, peer, deviceScope])

  // Takes the rows read since into the list, opens it when it is time, and
  // says which chats are late for it (chat-details.js).
  const settleList = useCallback(() => {
    const round = listRound.current
    if (!round || !alive.current) return
    setSessions((current) => current.some((item) => item.detailsPending && hydrated.current.get(item.id)?.executor === item.executor)
      ? current.map((item) => {
          const session = item.detailsPending ? hydrated.current.get(item.id) : null
          return session?.executor === item.executor
            ? { ...session, ...lastPrompt(item, session), head: item.head, updated_at: Math.max(item.updated_at, session.updated_at), title: item.title ?? session.title }
            : item
        })
      : current)
    const { open, late } = gate.round({ ...round, projects: projectsHere.current })
    setLateChats(late)
    if (open) setSessionsAnswered(true)
  }, [gate])
  const showLateChats = useCallback(() => {
    gate.show()
    setLateChats(gate.late())
  }, [gate])
  useEffect(() => {
    if (projectsAnswered) settleList()
  }, [projectsAnswered, settleList])

  // The chat list: every online machine's summary, merged. A daemon that names
  // its chats there is done with that; an older one's chats are read for it.
  const refreshSummaries = useCallback(async () => {
    if (summaryInFlight.current) return
    summaryInFlight.current = true
    try {
      if (pairedMachine) {
        const asked = madeChats.current.now()
        const list = await apiFor(pairedMachine.id).sessions()
        if (alive.current) {
          setSessions((current) => withLate(list, current, (row) => madeChats.current.after(row.id, asked)))
          setSessionsAnswered(true)
          setSummariesError(null)
          setConnection({ state: 'connected' })
        }
        return
      }
      const sources = machineList(devices).filter((device) => !deviceScope || device.id === deviceScope)
      const onlineMachines = sources.filter((device) => device.online !== false)
      const answers = await readSummaries(onlineMachines.map((machine) => machine.id), async (id) => {
        // A slow machine's answer can serve several lists: it is as old as its question.
        const asked = madeChats.current.now()
        return { ...await apiFor(id).call('GET', '/sync/summary', null, { timeoutMs: 15000 }), asked }
      })
      if (!alive.current) return
      const failed = answers.filter((answer) => answer.failed).length
      setMissingSources(sources.length - onlineMachines.length + failed)
      if (onlineMachines.length && failed === onlineMachines.length) {
        throw new Error('Your computers could not be reached.')
      }
      const rows = workspaceSummaries(mergeSyncedSummaries(answers.filter((answer) => answer.payload)), deviceScope)
      const cachedSession = (row) => {
        const session = hydrated.current.get(row.id)
        return session?.executor === row.executor ? session : null
      }
      // A row read before takes what the summary says now: its head and
      // time, and its status, attention and team when the daemon sends them.
      const list = rows.map((row) => {
        const cached = cachedSession(row)
        if (cached) return refreshedSession(cached, row)
        return row.harness ? syncedSession(row) : { ...syncedSession(row), detailsPending: true }
      })
      const askedAt = new Map(onlineMachines.map(({ id }) => [id, -1]))
      for (const { machine, payload } of answers) if (payload) askedAt.set(machine, payload.asked)
      setSessions((current) => withLate(list, current, ({ id, executor }) =>
        askedAt.has(executor) && madeChats.current.after(id, askedAt.get(executor))))
      setSummariesError(null)
      const named = (row) => Boolean(row.harness || cachedSession(row) || !row.executor)
      // No list waits for an archived chat, which is read after the others.
      const known = (row) => named(row) || archivedRef.current.has(row.id)
      const online = onlineMachines.map(({ id }) => id)
      if (!listRound.current) setTimeout(settleList, SETTLE_MS + 50)
      listRound.current = { rows, known, asked: online, heard: answers.filter((answer) => answer.payload || answer.failed).map(({ machine }) => machine) }

      // Rows an older daemon does not name, read all in one go, a few at once.
      const queue = detailQueue(rows, {
        known: named, reading: readingDetails.current, readAt: rowReadAt.current,
        first: [location.hash.slice(1), ...loadPins()], last: archivedRef.current,
      })
      const kept = new Set(gate.isOpen() ? [] : queue.slice(0, READ_AHEAD).map((row) => row.id))
      const readDetails = async () => {
        while (alive.current && queue.length) {
          const row = queue.shift()
          if (readingDetails.current.has(row.id)) continue
          readingDetails.current.add(row.id)
          rowReadAt.current.set(row.id, Date.now())
          try {
            // The computer that runs it may be away while another has a copy.
            const source = online.includes(row.executor) ? row.executor : row.source ?? row.executor
            const page = await readChatPage(row.executor, row.id, 0, { source, warm: kept.has(row.id) })
            if (!alive.current) return
            if (page?.events?.length) {
              foldedSeq.current.set(row.id, advanceCursor(-1, page))
              hydrated.current.set(row.id, syncedSession(row, page.events))
            }
          } catch {
            // It is tried again in a while; until then the list does not hold it.
          } finally {
            readingDetails.current.delete(row.id)
          }
          if (!readingDetails.current.size || readingDetails.current.size % READS_AT_ONCE === 0) settleList()
        }
        if (!readingDetails.current.size) settleList()
      }
      for (let n = readingDetails.current.size; n < Math.min(READS_AT_ONCE, queue.length); n += 1) void readDetails()
      settleList()
      if (warmInFlight.current) return
      // The newest chats are read ahead, once. Rows read before
      // whose log moved on, on a daemon whose summary does not say their status,
      // are read from where they stopped: a worker's status moves only in its
      // log there, and without this its row stayed at what it said when first
      // read (starting, for a worker), so an approval it waited on never
      // reached Needs you and its team bar never moved. Every streamed word
      // moves a busy chat's log, so those reads are few a poll, the newest
      // first, each row at most once in a while, and never for a chat that is
      // open: its own poll reads the same pages and folds them into its row.
      if (gate.isOpen()) readAhead.current ??= rows.filter((row) => row.executor && row.harness && !cachedSession(row)).slice(0, READ_AHEAD)
      const ahead = (readAhead.current ?? []).splice(0)
      const stale = staleSummaryRows(rows, {
        folded: foldedSeq.current,
        cached: (row) => Boolean(cachedSession(row)),
        watched: (row) => chatPolls.current.has(row.id)
          && (cursors.current.get(row.id) ?? -1) <= (foldedSeq.current.get(row.id) ?? -1),
        readAt: rowReadAt.current,
        now: Date.now(),
      })
      const work = [
        ...ahead.map((row) => ({ row, from: 0 })),
        ...stale.map((row) => ({ row, from: (foldedSeq.current.get(row.id) ?? -1) + 1 })),
      ]
      if (!work.length) return
      let next = 0
      const worker = async () => {
        while (alive.current && next < work.length) {
          const { row, from } = work[next]
          next += 1
          // A read that brings nothing, or fails, still waits its turn again.
          rowReadAt.current.set(row.id, Date.now())
          try {
            const page = await readChatPage(row.executor, row.id, from, { warm: from === 0 })
            if (!alive.current) return
            if (!page?.events?.length) continue
            if (from === 0) {
              foldedSeq.current.set(row.id, advanceCursor(-1, page))
              const session = syncedSession(row, page.events)
              hydrated.current.set(row.id, session)
              continue
            }
            foldIntoRow(row, page.events)
          } catch {
            // A row whose log cannot be read still lists; opening it retries.
          }
        }
      }
      // Keep the list polling even if a machine is slow to serve its history.
      warmInFlight.current = true
      void Promise.all(Array.from({ length: Math.min(3, work.length) }, worker)).finally(() => {
        warmInFlight.current = false
      })
    } catch (error) {
      if (alive.current) {
        setSummariesError(error?.message ?? 'Your chats could not be reached.')
      }
      if (pairedMachine && alive.current) {
        setConnection({ state: 'error', error: error.message })
        if (error.status === 404) {
          setChats({})
          setSessions([])
          hydrated.current.clear()
          foldedSeq.current.clear()
          rowReadAt.current.clear()
          cursors.current.clear()
        }
      }
      throw error
    } finally {
      summaryInFlight.current = false
    }
  }, [devices, apiFor, pairedMachine, readChatPage, foldIntoRow, deviceScope, readSummaries, gate, settleList])

  useEffect(() => {
    const poll = startPolling(refreshDevices, { interval: 30000, maxDelay: 120000 })
    // A computer that comes back shows at once instead of at the next poll.
    const quiet = peer?.onPresence?.((event) => {
      if (outdates(devicesRef.current, event)) poll.nudge()
    })
    return () => {
      quiet?.()
      poll.stop()
    }
  }, [refreshDevices, peer])

  useEffect(() => {
    if (!devicesAnswered) return
    return startPolling(refreshSummaries, { interval: 5000, maxDelay: 30000 }).stop
  }, [devicesAnswered, refreshSummaries])

  // The open chat's transcript, folded from the range route on a short timer.
  useEffect(() => {
    let cancelled = false
    const polls = chatPolls.current
    const watches = new Map()
    const late = staleChats.current
    const setStale = (id, stale) => {
      if (stale) late.add(id)
      else late.delete(id)
      setReconnecting(Object.fromEntries([...late].map((chat) => [chat, true])))
    }
    const tick = async (id, signal) => {
      const chat = chatsRef.current[id]
      if (!chat?.executor) return
      const watch = watches.get(id)
      watch?.asked()
      try {
        let cursor = cursors.current.get(id) ?? -1
        // Drain a backlog without making it wait a full poll per page.
        // Publish each page before asking for the next so a slow continuation
        // cannot keep the pane on its loading screen or discard earlier pages.
        for (let n = 0; n < 8; n++) {
          const page = await readChatPage(chat.executor, id, cursor + 1, { signal })
          if (cancelled || !alive.current || !polls.has(id)) return
          watch?.answered()
          const events = Array.isArray(page?.events) ? page.events : []
          const next = advanceCursor(cursor, page)
          // The chat's row in the list takes its status from these pages
          // while the chat is open, instead of a second read of its log.
          if (events.length && !pairedMachine) {
            foldIntoRow({ id, executor: chat.executor, head: page?.head, updatedAt: 0 }, events)
          }
          if (events.length) {
            const snapshot = !pairedMachine && cursor < 0
              ? events.findLast((event) => event?.type === 'session.created' || event?.type === 'session.updated')?.session
              : null
            setChats((current) => {
              const existing = current[id]
              if (!existing || existing.executor !== chat.executor) return current
              const latest = snapshot && !existing.harness ? { ...existing, harness: snapshot.harness } : existing
              return { ...current, [id]: foldEvents({ ...latest, timeline: [...latest.timeline] }, events) }
            })
            const title = events.findLast((event) => event?.type === 'session.updated' && event.session?.title)?.session.title
            const first = !title && events.find((event) => event?.type === 'message.added' && event.message?.role === 'user'
              && typeof event.message.text === 'string' && event.message.text.trim())?.message.text
            if (title || first) {
              setSessions((current) => current.map((session) =>
                session.id === id && (title || !session.title) ? { ...session, title: title || titleFrom(first) } : session,
              ))
            }
          }
          setChatLoads((current) => (current[id] === 'ready' ? current : { ...current, [id]: 'ready' }))
          if (next <= cursor) break
          cursor = next
          cursors.current.set(id, cursor)
          if (!(cursor + 1 < page.head)) break
        }
      } catch (error) {
        if (!cancelled && !signal.aborted && alive.current && polls.has(id)) {
          setChatLoads((current) => (current[id] === 'ready' ? current : { ...current, [id]: 'error' }))
        }
        throw error
      }
    }
    for (const id of watched) {
      watches.set(id, staleWatch((stale) => setStale(id, stale)))
      polls.set(id, startPolling((signal) => tick(id, signal)))
      // Load pending decisions once when opening a chat in Account mode.
      if (!pairedMachine) {
        const chat = chatsRef.current[id]
        if (chat?.executor) {
          apiFor(chat.executor)
            .decisions(id)
            .then((list) => {
              if (cancelled || !alive.current) return
              setChats((current) =>
                current[id] ? { ...current, [id]: { ...current[id], decisionsList: list ?? [] } } : current,
              )
            })
            .catch(() => {})
        }
      }
    }
    return () => {
      cancelled = true
      for (const { stop } of polls.values()) stop()
      polls.clear()
      for (const { stop } of watches.values()) stop()
      late.clear()
      setReconnecting({})
    }
  }, [watched, apiFor, pairedMachine, readChatPage, foldIntoRow])

  const refreshChat = useCallback(async (id) => {
    const poll = chatPolls.current.get(id)
    if (!poll) throw new Error('This chat is not connected.')
    // What a late chat still waits for will not come.
    await (staleChats.current.has(id) ? poll.restart() : poll.refresh())
  }, [])

  const catchUpChat = useCallback((id) => chatPolls.current.get(id)?.nudge(), [])

  // ---- capabilities & per-machine resources ----

  const capabilitiesFor = useCallback(
    async (deviceId, { force = false } = {}) => {
      const machine = deviceId ?? machineRef.current
      if (!machine) return null
      if (!force && capsInFlight.current.has(machine)) return capsInFlight.current.get(machine)
      const request = apiFor(machine)
        .capabilities()
        .then((caps) => {
          if (alive.current) {
            setCapabilitiesByDevice((current) => ({ ...current, [machine]: caps }))
            if (machine === machineRef.current) setCapabilities(caps)
          }
          return caps
        })
        .catch(() => capsRef.current[machine] ?? null)
        .finally(() => capsInFlight.current.delete(machine))
      capsInFlight.current.set(machine, request)
      return request
    },
    [apiFor],
  )

  // The last answer of a device, to draw with while it is asked again.
  const lastCapabilities = useCallback((deviceId) => capsRef.current[deviceId] ?? null, [])

  const refreshCapabilities = useCallback(
    async (deviceId = null) => capabilitiesFor(deviceId ?? machineRef.current, { force: true }),
    [capabilitiesFor],
  )

  const refreshMachines = useCallback(async () => {
    const targetMachine = machineRef.current
    if (!targetMachine || pairedMachine) return
    try {
      const list = (await apiFor(targetMachine).machines()) ?? []
      if (!alive.current || machineRef.current !== targetMachine) return
      setMachines(list)
      setMachinesAnswered(true)
    } catch {
      if (alive.current && machineRef.current === targetMachine) setMachinesAnswered(true)
    }
  }, [apiFor, pairedMachine])

  const refreshProjects = useCallback(async () => {
    const targetMachine = machineRef.current
    if (!targetMachine) return
    try {
      const list = await apiFor(targetMachine).projects()
      if (!alive.current || machineRef.current !== targetMachine) return
      setProjects(Array.isArray(list) ? list : [])
      setProjectsMachine(targetMachine)
      setProjectsAnswered(true)
    } catch {
      if (alive.current && machineRef.current === targetMachine) setProjectsAnswered(true)
    }
  }, [apiFor])

  const refreshPlugins = useCallback(async () => {
    const targetMachine = machineRef.current
    if (!targetMachine || pairedMachine) return
    try {
      const client = apiFor(targetMachine)
      const [pluginList, catalogList] = await Promise.all([client.plugins(), client.marketplaceCatalog()])
      if (!alive.current || machineRef.current !== targetMachine) return
      setPlugins(pluginList ?? NO_PLUGINS)
      setCatalog(catalogList ?? EMPTY_CATALOG)
      setPluginsError(null)
    } catch (err) {
      if (alive.current && machineRef.current === targetMachine) setPluginsError(errorCopy(err))
    }
  }, [apiFor, pairedMachine])

  const refreshMarketplaces = useCallback(async () => {
    const targetMachine = machineRef.current
    if (!targetMachine || pairedMachine) return
    try {
      const client = apiFor(targetMachine)
      const [marketList, catalogList] = await Promise.all([client.marketplaces(), client.marketplaceCatalog()])
      if (!alive.current || machineRef.current !== targetMachine) return
      setMarketplaces(Array.isArray(marketList) ? marketList : [])
      setCatalog(catalogList ?? EMPTY_CATALOG)
      setMarketplacesError(null)
    } catch (err) {
      if (alive.current && machineRef.current === targetMachine) setMarketplacesError(errorCopy(err))
    }
  }, [apiFor, pairedMachine])

  const refreshMcpServers = useCallback(async () => {
    const targetMachine = machineRef.current
    if (!targetMachine || pairedMachine) return
    try {
      const list = (await apiFor(targetMachine).mcpServers()) ?? []
      if (!alive.current || machineRef.current !== targetMachine) return
      setMcpServers(list)
      setMcpServersAnswered(true)
    } catch {
      if (alive.current && machineRef.current === targetMachine) setMcpServersAnswered(true)
    }
  }, [apiFor, pairedMachine])

  const refreshAutomations = useCallback(async () => {
    const targetMachine = machineRef.current
    if (!targetMachine || pairedMachine) return
    try {
      const list = (await apiFor(targetMachine).automations()) ?? []
      if (!alive.current || machineRef.current !== targetMachine) return
      setAutomations(list)
      setAutomationsAnswered(true)
      setAutomationsError(false)
    } catch {
      if (alive.current && machineRef.current === targetMachine) {
        setAutomationsAnswered(true)
        setAutomationsError(true)
      }
    }
  }, [apiFor, pairedMachine])

  // Load capabilities + projects + (in Account mode) plugins, marketplaces, MCP,
  // automations, and machines whenever the target machine changes or retries.
  const pluginListsFor = useRef(machineId)
  useEffect(() => {
    // Another machine's plugins and update count are not this one's, whether
    // or not this one answers. A retry of the same machine keeps them.
    if (pluginListsFor.current !== machineId) {
      pluginListsFor.current = machineId
      setPlugins(NO_PLUGINS)
      setMarketplaces([])
      setCatalog(EMPTY_CATALOG)
    }
    if (!machineId) {
      setMachineLoading(false)
      setMachineError(null)
      return undefined
    }
    let cancelled = false
    setMachineLoading(true)
    setMachineError(null)
    capabilitiesFor(machineId, { force: machineAttempt > 0 })
      .then((caps) => {
        if (cancelled || !alive.current) return
        setMachineLoading(false)
        if (caps) setCapabilities(caps)
        else setMachineError('This computer could not be reached. Check that it is online, then try again.')
      })
      .catch(() => {})
    void refreshProjects()
    if (!pairedMachine) {
      setPluginCatalogPending(true)
      setPluginsError(null)
      setMarketplacesError(null)
      Promise.all([refreshPlugins(), refreshMarketplaces()]).finally(() => {
        if (!cancelled && alive.current) setPluginCatalogPending(false)
      })
      void refreshMcpServers()
      void refreshAutomations()
      void refreshMachines()
    }
    return () => {
      cancelled = true
    }
  }, [
    machineId,
    machineAttempt,
    pairedMachine,
    capabilitiesFor,
    refreshProjects,
    refreshPlugins,
    refreshMarketplaces,
    refreshMcpServers,
    refreshAutomations,
    refreshMachines,
  ])

  // ---- chat actions ----

  const ensureChat = useCallback((session) => {
    if (!session?.id || (deviceScope && session.executor !== deviceScope)) return
    // A fork opens before any list carries it, like a chat made here.
    setSessions((current) => (current.some((row) => row.id === session.id) ? current : [session, ...current]))
    setChats((current) =>
      current[session.id] ? current : { ...current, [session.id]: chatFromSession(session, { statusSnapshot: Boolean(pairedMachine) }) },
    )
  }, [pairedMachine, deviceScope])

  const watchChats = useCallback((ids) => {
    const next = [...new Set(Array.isArray(ids) ? ids : [])].sort()
    setWatched((current) =>
      current.length === next.length && current.every((id, index) => id === next[index]) ? current : next,
    )
  }, [])

  const executorOf = useCallback(
    (chatId) =>
      chatsRef.current[chatId]?.executor ??
      sessionsRef.current.find((session) => session.id === chatId)?.executor ??
      (pairedMachine ? machineRef.current : null),
    [pairedMachine],
  )
  const apiForChat = useCallback((id) => {
    const executor = executorOf(id)
    return executor ? apiFor(executor) : offlineWebApi()
  }, [apiFor, executorOf])

  // A chat this console just made, before any list carries it.
  const takeNewChat = useCallback((session) => {
    ensureChat(session)
    madeChats.current.add(session.id)
    setSessions((current) => [session, ...current.filter((row) => row.id !== session.id)])
  }, [ensureChat])

  const createChat = useCallback(
    async (
      text,
      workspace,
      harness,
      model,
      fast,
      effort,
      permissionMode,
      {
        deviceId = null,
        mentionedChats = [],
        endpointId = null,
        appAccountId = null,
        attachments = [],
        returnDelivery = false,
        botId = null,
        participantBotIds = null,
        worktree = false,
        requestId = null, firstRequestId = null,
      } = {},
    ) => {
      const machine = deviceScope ?? deviceId ?? machineRef.current
      if (deviceScope && (!scopeUsable || (deviceId && deviceId !== deviceScope))) {
        throw new Error('This chat can only start on the selected device.')
      }
      const client = apiFor(machine)
      const created = await client.createSession({
        harness,
        workspace,
        model,
        effort,
        permissionMode,
        fast,
        endpointId,
        appAccountId,
        botId,
        participantBotIds,
        worktree,
        synced: !pairedMachine,
        requestId,
      })
      const session = pairedMachine ? created : { ...created, executor: created.executor ?? machine }
      takeNewChat(session)
      const delivery = firstMessageDelivery(client, session.id, text, mentionedChats, attachments, () => {
        // The caller holds the message, and says it in its own box.
        if (returnDelivery) return
        setChats((current) => {
          const chat = current[session.id]
          if (!chat) return current
          return {
            ...current,
            [session.id]: foldEvents({ ...chat, timeline: [...chat.timeline] }, [
              {
                type: 'daemon.error',
                id: `send-failed-${Date.now()}`,
                seq: null,
                message: 'The first message could not be sent.',
              },
            ]),
          }
        })
      }, firstRequestId)
      void delivery.then(() => catchUpChat(session.id), () => {})
      if (returnDelivery) return { id: session.id, delivery }
      delivery.catch(() => {})
      return session.id
    },
    [apiFor, catchUpChat, takeNewChat, pairedMachine, deviceScope, scopeUsable],
  )

  const sendPrompt = useCallback(
    async (chatId, text, mentioned = [], attachments = [], options = {}) => {
      const executor = executorOf(chatId)
      if (!executor) throw new Error('This chat is not connected to a device.')
      const reply = await apiFor(executor).prompt(chatId, text, mentioned, attachments, options)
      catchUpChat(chatId)
      return reply
    },
    [apiFor, catchUpChat, executorOf],
  )

  // A chat as its machine just answered it, into its row and its open record.
  // A machine can leave out that the chat runs on it.
  const takeSession = useCallback((id, answer) => {
    if (answer?.id !== id) return
    const session = answer.executor ? answer : { ...answer, executor: executorOf(id) }
    const cached = hydrated.current.get(id)
    if (cached && (cached.updated_at ?? 0) <= session.updated_at) {
      hydrated.current.set(id, rowFromSession(cached, session))
    }
    setSessions(current => current.map(row =>
      row.id === id && (row.updated_at ?? 0) <= session.updated_at ? rowFromSession(row, session) : row,
    ))
    setChats(current => current[id]
      ? { ...current, [id]: mergeSessionIntoChat(current[id], session) }
      : current)
  }, [executorOf])

  const updateChatSettings = useCallback(
    async (chatId, settings) => {
      const reply = await apiForChat(chatId).updateSettings(chatId, settings)
      if (alive.current) takeSession(chatId, reply?.result ?? reply)
      catchUpChat(chatId)
      return reply
    },
    [apiForChat, catchUpChat, takeSession],
  )

  const goOnAfterLimit = useCallback(async (chatId, action, app) => {
    const session = await apiForChat(chatId).goOnAfterLimit(chatId, action, app)
    if (alive.current) takeSession(chatId, session)
    catchUpChat(chatId)
  }, [apiForChat, catchUpChat, takeSession])

  const answerDecision = useCallback(
    async (decisionId, choice) => {
      const chat = Object.values(chatsRef.current).find(
        (row) =>
          row.pendingDecisionId === decisionId ||
          row.timeline.some((item) => item.kind === 'decision' && item.id === decisionId),
      )
      if (!chat?.executor) return Promise.reject(new Error('That decision is not in a reachable chat.'))
      const reply = await apiFor(chat.executor).answer(decisionId, choice)
      catchUpChat(chat.id)
      return reply
    },
    [apiFor, catchUpChat],
  )

  const chatAction = useCallback(
    async (chatId, run) => {
      const executor = executorOf(chatId)
      const reply = await run(apiFor(executor))
      catchUpChat(chatId)
      return reply
    },
    [apiFor, catchUpChat, executorOf],
  )

  const stopChat = useCallback((chatId) => chatAction(chatId, (client) => client.stop(chatId)), [chatAction])
  const interruptChat = useCallback(
    (chatId) => chatAction(chatId, (client) => client.interrupt(chatId)),
    [chatAction],
  )
  const resumeChat = useCallback((chatId) => chatAction(chatId, (client) => client.resume(chatId)), [chatAction])
  const wakeChat = useCallback((chatId) => chatAction(chatId, (client) => client.wake(chatId)), [chatAction])
  const queueMessage = useCallback(
    (chatId, text, mentioned = [], attachments = [], options) =>
      chatAction(chatId, (client) => client.queue(chatId, text, mentioned, attachments, options)),
    [chatAction],
  )
  const removeQueued = useCallback(
    (chatId, itemId) => chatAction(chatId, (client) => client.queueRemove(chatId, itemId)),
    [chatAction],
  )
  const steerQueued = useCallback(
    (chatId, itemId) => chatAction(chatId, (client) => client.queueSteer(chatId, itemId)),
    [chatAction],
  )
  const steerMessage = useCallback(
    (chatId, text, mentioned = [], attachments = [], options) =>
      chatAction(chatId, (client) => client.steer(chatId, text, mentioned, attachments, options)),
    [chatAction],
  )
  const resumeQueue = useCallback(
    (chatId) => chatAction(chatId, (client) => client.queueResume(chatId)),
    [chatAction],
  )
  const renameChat = useCallback(
    async (chatId, title) => {
      const reply = await chatAction(chatId, (client) => client.rename(chatId, title))
      setSessions((current) => current.map((s) => (s.id === chatId ? { ...s, title } : s)))
      setChats((current) => (current[chatId] ? { ...current, [chatId]: { ...current[chatId], title } } : current))
      return reply
    },
    [chatAction],
  )

  const { titling, whileTitling } = useTitling()
  const regenerateTitle = useCallback((id) => whileTitling(id, async () => {
    const session = await chatAction(id, (client) => client.regenerateTitle(id))
    if (!alive.current || session?.id !== id) return
    takeSession(id, session)
    setChats((current) => (current[id] ? { ...current, [id]: { ...current[id], title: session.title } } : current))
  }), [chatAction, takeSession, whileTitling])

  const moveChat = useCallback(
    async (chatId, projectId) => {
      const reply = await chatAction(chatId, (client) => client.moveChat(chatId, projectId))
      const session = reply?.result ?? null
      if (session?.id === chatId) {
        setSessions((current) => current.map((s) => (s.id === chatId ? { ...s, ...session } : s)))
        setChats((current) =>
          current[chatId] ? { ...current, [chatId]: mergeSessionIntoChat(current[chatId], session) } : current,
        )
      }
      return session
    },
    [chatAction],
  )

  const switchChatApp = useCallback(async (id, expected, harness, appAccountId = null) => {
    const session = await chatAction(id, client => client.switchChatApp(id, expected, harness, appAccountId))
    if (!alive.current) return
    takeSession(id, session)
    catchUpChat(id)
  }, [catchUpChat, chatAction, takeSession])

  const setNextApp = useCallback(async (id, next) => {
    const session = await chatAction(id, client => client.setNextApp(id, next))
    if (!alive.current) return
    takeSession(id, session)
    catchUpChat(id)
  }, [catchUpChat, chatAction, takeSession])

  // The client for the machine that runs a chat: the chat's own executor,
  // or the selected machine for a chat it lists as its own.
  const chatApi = useCallback(
    (chatId) => {
      const executor = chatsRef.current[chatId]?.executor ?? sessionsRef.current.find((s) => s.id === chatId)?.executor ?? null
      if (!executor && !pairedMachine) return offlineWebApi()
      return chatClient({ api, apiFor, thisDevice: thisDeviceRef.current }, executor)
    },
    [api, apiFor, pairedMachine],
  )

  // Stop a chat's team on the machine that runs it: everything under the
  // chat, and the chat itself with `includeSelf` (stop-tree.js). Resolves
  // each member's outcome and never throws.
  const stopTree = useCallback(
    async (chatId, { includeSelf = false } = {}) => {
      const outcome = await stopTreeOn(chatApi(chatId), { chatId, sessions: sessionsRef.current, includeSelf })
      catchUpChat(chatId)
      return outcome
    },
    [chatApi, catchUpChat],
  )

  // The team bar's Stop all: everyone under a chat; the chat stays up.
  const stopTeam = useCallback((chatId) => stopTree(chatId), [stopTree])

  const firstNameFor = useCallback(
    async (chatId) => {
      const name = (words) => (words ? titleFrom(words).trim() || null : null)
      const folded = firstPromptText(chatsRef.current[chatId]?.timeline)
      if (folded) return name(folded)
      const executor = executorOf(chatId)
      if (!executor) return null
      try {
        const page = await apiFor(executor).call(
          'GET',
          `/sync/sessions/${encodeURIComponent(chatId)}/events?from=0`,
          null,
          { timeoutMs: 8000 },
        )
        const events = Array.isArray(page?.events) ? page.events : []
        const first = events.find((e) => e?.type === 'message.added' && e.message?.role === 'user' && e.message?.text?.trim())
        return first ? name(first.message.text) : null
      } catch {
        return null
      }
    },
    [apiFor, executorOf],
  )

  // Archiving is browser-local (same localStorage store as desktop).
  const applyArchived = useCallback((id, value) => {
    let saved = true
    setArchived((current) => {
      const next = withArchived(current, id, value)
      saved = saveArchived(next)
      return next
    })
    return saved
  }, [])

  // The same question as on the desktop, with the same rules: the team is
  // read after the answer, a stop or a delete keeps the question open on what
  // did not go (team-teardown.js).
  const askTeam = useCallback((id, action) => new Promise((resolve) => setTeamAsk({ id, action, resolve })), [])
  const answerTeamAsk = useCallback((choice) => {
    setTeamAsk((current) => {
      current?.resolve(choice)
      return answeredAsk(current, choice)
    })
  }, [])
  const settleTeamAsk = useCallback((id, failures) => {
    setTeamAsk((current) => settledAsk(current, id, failures))
  }, [])

  const setChatArchived = useCallback(
    (id, value) => {
      if (pairedMachine) return false
      const asking = value ? descendantsOf(sessionsRef.current, id) : []
      if (asking.length === 0) return applyArchived(id, value)
      return askTeam(id, 'archive').then(async (choice) => {
        if (choice == null) return false
        let plan
        try {
          plan = await archiveTeam({ id, choice, sessions: () => sessionsRef.current, stopTree })
        } catch (err) {
          // The question must not stay stuck on "Stopping": it says why.
          settleTeamAsk(id, teardownFailure(id, sessionsRef.current, err))
          return false
        }
        const { archive, failures } = plan
        settleTeamAsk(id, failures)
        let saved = false
        for (const one of archive) {
          const ok = applyArchived(one, true)
          if (one === id) saved = ok
        }
        return saved
      })
    },
    [pairedMachine, applyArchived, askTeam, settleTeamAsk, stopTree],
  )

  const deleteChat = useCallback(
    async (id) => {
      if (pairedMachine) return UNAVAILABLE()
      const forget = (ids) => {
        waitingMessages.dropChats(ids)
        for (const one of ids) {
          chatPolls.current.get(one)?.stop()
          chatPolls.current.delete(one)
          chatPages.drop(executorOf(one), one)
          applyArchived(one, false)
          hydrated.current.delete(one)
          foldedSeq.current.delete(one)
          rowReadAt.current.delete(one)
          cursors.current.delete(one)
        }
        setSessions((current) => current.filter((s) => !ids.has(s.id)))
        setChats((current) => {
          const next = { ...current }
          for (const one of ids) delete next[one]
          return next
        })
      }
      const asking = descendantsOf(sessionsRef.current, id)
      const choice = asking.length > 0 ? await askTeam(id, 'delete') : 'alone'
      if (choice == null) return false
      if (choice !== 'delete') {
        await apiForChat(id).deleteSession(id)
        forget(new Set([id]))
        return true
      }
      let result
      try {
        result = await deleteTeam({
          id,
          sessions: () => sessionsRef.current,
          stopTree,
          deleteOne: (one) => apiForChat(one).deleteSession(one),
        })
      } catch (err) {
        settleTeamAsk(id, teardownFailure(id, sessionsRef.current, err))
        return false
      }
      // The question names what stayed, the chat itself included.
      const { gone, leadError } = result
      const named = !leadError || result.failures.some((one) => one.id === id)
      const failures = named ? result.failures : [...result.failures, ...teardownFailure(id, sessionsRef.current, leadError)]
      forget(gone)
      settleTeamAsk(id, failures)
      return gone.has(id)
    },
    [pairedMachine, askTeam, apiForChat, chatPages, executorOf, applyArchived, settleTeamAsk, stopTree],
  )

  // ---- models & endpoints ----

  const modelConnections = useConnections({
    clientFor: apiFor,
    keyFor: (deviceId) => deviceId ?? machineRef.current ?? '',
  })

  const modelsFor = useCallback(
    async (harnessId, deviceId = null) => {
      const key = `${deviceId ?? machineRef.current}:${harnessId}`
      if (modelsByHarness[key]?.length) return modelsByHarness[key]
      const list = (await apiFor(deviceId).models(harnessId)) ?? []
      if (list.length) setModelsByHarness((current) => ({ ...current, [key]: list }))
      return list
    },
    [apiFor, modelsByHarness],
  )

  const refreshModels = useCallback(
    async (harnessId, deviceId = null) => {
      const targetDevice = deviceId ?? machineRef.current
      const client = apiFor(targetDevice)
      await client.catalogRefresh(harnessId)
      await refreshCapabilities(targetDevice)
      const key = `${targetDevice}:${harnessId}`
      const list = (await client.models(harnessId)) ?? []
      if (!alive.current) return list
      setModelsByHarness((current) => {
        if (!list.length) {
          if (!(key in current)) return current
          const next = { ...current }
          delete next[key]
          return next
        }
        return { ...current, [key]: list }
      })
      return list
    },
    [apiFor, refreshCapabilities],
  )

  const endpointsFor = useCallback(
    async (harnessId, deviceId = null) => {
      const key = `${deviceId ?? machineRef.current}:${harnessId}`
      try {
        const list = (await apiFor(deviceId).modelEndpoints({ harness: harnessId })) ?? []
        setEndpointsByHarness((current) => ({ ...current, [key]: list }))
        return list
      } catch {
        return endpointsByHarness[key] ?? []
      }
    },
    [apiFor, endpointsByHarness],
  )

  const refreshEndpoints = useCallback(
    async (harnessId, deviceId = null) => {
      const key = `${deviceId ?? machineRef.current}:${harnessId}`
      try {
        const list = (await apiFor(deviceId).modelEndpoints({ harness: harnessId })) ?? []
        setEndpointsByHarness((current) => ({ ...current, [key]: list }))
        return list
      } catch {
        return endpointsByHarness[key] ?? []
      }
    },
    [apiFor, endpointsByHarness],
  )

  const endpointModelsFor = useCallback(
    async (endpointId, deviceId = null) => {
      if (!endpointId) return []
      try {
        return (await apiFor(deviceId).endpointModels(endpointId)) ?? []
      } catch {
        return []
      }
    },
    [apiFor],
  )

  const setChatEndpoint = useCallback(
    async (chatId, endpointId = null, _deviceId = null, model = null) => {
      const executor = executorOf(chatId)
      const session = await apiFor(executor).setSessionEndpoint(chatId, endpointId, model)
      ensureChat(session)
      return session
    },
    [apiFor, ensureChat, executorOf],
  )

  // ---- slash commands, files, projects ----

  const commandsRev = capabilities?.commands_rev ?? null

  const commandsFor = useCallback(
    async ({ harness, workspace = null, session = null, deviceId = null }) =>
      apiFor(deviceId).commands({ harness, workspace, session }),
    [apiFor],
  )

  const filesFor = useCallback(
    async ({ workspace = null, session = null, deviceId = null, q = '', signal = null }) =>
      apiFor(deviceId).files({ workspace, session, q }, { signal }),
    [apiFor],
  )

  const addProject = useCallback(
    async (folders, { deviceId = null } = {}) => {
      const targetDevice = deviceId ?? machineRef.current
      const project = await apiFor(targetDevice).createProject({ folders })
      machineProjectsChanged(targetDevice)
      if (targetDevice === machineRef.current) await refreshProjects()
      return project
    },
    [apiFor, refreshProjects],
  )

  const removeProject = useCallback(
    async (projectId, deviceId = null) => {
      const targetDevice = deviceId ?? machineRef.current
      await apiFor(targetDevice).removeProject(projectId)
      machineProjectsChanged(targetDevice)
      if (targetDevice === machineRef.current) await refreshProjects()
    },
    [apiFor, refreshProjects],
  )

  // ---- harnesses & sign-in ----

  const installHarness = useCallback(
    async (machine, harnessId, { deviceId = null, ...options } = {}) => {
      const targetDevice = deviceId ?? machineRef.current
      await apiFor(targetDevice).installHarness(machine, harnessId, options)
      await Promise.all([refreshMachines(), refreshCapabilities(targetDevice)])
    },
    [apiFor, refreshMachines, refreshCapabilities],
  )

  const updateHarness = useCallback(
    async (machine, harnessId, { deviceId = null } = {}) => {
      const targetDevice = deviceId ?? machineRef.current
      await apiFor(targetDevice).updateHarness(machine, harnessId)
      await Promise.all([refreshMachines(), refreshCapabilities(targetDevice)])
    },
    [apiFor, refreshMachines, refreshCapabilities],
  )

  const checkAppUpdates = useCallback(
    async (deviceId = null) => {
      const targetDevice = deviceId ?? machineRef.current
      const reply = await apiFor(targetDevice).checkAppUpdates()
      await refreshCapabilities(targetDevice)
      return reply
    },
    [apiFor, refreshCapabilities],
  )

  const signIn = useCallback(
    (harnessId, { method, onBeat, deviceId } = {}) => {
      const machine = deviceId ?? machineRef.current
      return relayAppSignIn(apiFor(machine), harnessId, {
        method,
        onBeat,
        onSettled: async () => {
          await refreshCapabilities(machine)
        },
      })
    },
    [apiFor, refreshCapabilities],
  )
  const feedSignIn = useCallback(
    (harnessId, text, deviceId) => apiFor(deviceId).signInInput(harnessId, text),
    [apiFor],
  )
  const stopSignIn = useCallback((harnessId, deviceId) => apiFor(deviceId).stopSignIn(harnessId), [apiFor])

  // ---- plugins & marketplaces ----

  const stagePlugin = useCallback(
    async (source) => {
      if (pairedMachine) return UNAVAILABLE()
      return apiFor(null).stagePlugin(source)
    },
    [apiFor, pairedMachine],
  )

  const cancelStagedPlugin = useCallback(
    async (stageId) => {
      if (pairedMachine) return UNAVAILABLE()
      return apiFor(null).cancelStagedPlugin(stageId)
    },
    [apiFor, pairedMachine],
  )

  const installStagedPlugin = useCallback(
    async (stageId, where) => {
      if (pairedMachine) return UNAVAILABLE()
      const reply = await apiFor(null).installStagedPlugin(stageId, where)
      await Promise.all([refreshPlugins(), refreshCapabilities()])
      return reply
    },
    [apiFor, pairedMachine, refreshPlugins, refreshCapabilities],
  )

  const setPluginEnabled = useCallback(
    async (id, enabled) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).setPluginEnabled(id, enabled)
      await Promise.all([refreshPlugins(), refreshCapabilities()])
    },
    [apiFor, pairedMachine, refreshPlugins, refreshCapabilities],
  )

  const removePlugin = useCallback(
    async (id) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).removePlugin(id)
      await Promise.all([refreshPlugins(), refreshCapabilities()])
    },
    [apiFor, pairedMachine, refreshPlugins, refreshCapabilities],
  )

  const addMarketplace = useCallback(
    async (source) => {
      if (pairedMachine) return UNAVAILABLE()
      const reply = await apiFor(null).addMarketplace(source)
      await refreshMarketplaces()
      return reply
    },
    [apiFor, pairedMachine, refreshMarketplaces],
  )

  const refreshMarketplace = useCallback(
    async (name) => {
      if (pairedMachine) return UNAVAILABLE()
      const reply = await apiFor(null).refreshMarketplace(name)
      await refreshMarketplaces()
      return reply
    },
    [apiFor, pairedMachine, refreshMarketplaces],
  )

  const setMarketplaceEnabled = useCallback(
    async (name, enabled) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).setMarketplaceEnabled(name, enabled)
      await refreshMarketplaces()
    },
    [apiFor, pairedMachine, refreshMarketplaces],
  )

  const removeMarketplace = useCallback(
    async (name) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).removeMarketplace(name)
      await refreshMarketplaces()
    },
    [apiFor, pairedMachine, refreshMarketplaces],
  )

  // ---- MCP servers ----

  const addMcpServer = useCallback(
    async (targetMachine, entry) => {
      if (pairedMachine) return UNAVAILABLE()
      const added = await apiFor(null).addMcpServer(targetMachine, entry)
      await refreshMcpServers()
      return added
    },
    [apiFor, pairedMachine, refreshMcpServers],
  )

  const removeMcpServer = useCallback(
    async (id) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).removeMcpServer(id)
      await refreshMcpServers()
    },
    [apiFor, pairedMachine, refreshMcpServers],
  )

  const setMcpServerEnabled = useCallback(
    async (id, enabled) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).setMcpServerEnabled(id, enabled)
      await refreshMcpServers()
    },
    [apiFor, pairedMachine, refreshMcpServers],
  )

  const acknowledgeMcpServerKey = useCallback(
    async (id) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).acknowledgeMcpServerKey(id)
      await refreshMcpServers()
    },
    [apiFor, pairedMachine, refreshMcpServers],
  )

  // ---- automations ----

  const saveAutomation = useCallback(
    async (rule) => {
      if (pairedMachine) return UNAVAILABLE()
      const saved = await apiFor(null).saveRule(rule)
      await refreshAutomations()
      return saved
    },
    [apiFor, pairedMachine, refreshAutomations],
  )

  const removeAutomation = useCallback(
    async (ruleId) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).removeRule(ruleId)
      await refreshAutomations()
    },
    [apiFor, pairedMachine, refreshAutomations],
  )

  const enableAutomation = useCallback(
    async (ruleId, enabled) => {
      if (pairedMachine) return UNAVAILABLE()
      await apiFor(null).setRuleEnabled(ruleId, enabled)
      await refreshAutomations()
    },
    [apiFor, pairedMachine, refreshAutomations],
  )

  const runAutomation = useCallback(
    async (ruleId) => {
      if (pairedMachine) return UNAVAILABLE()
      const session = await apiFor(null).runRule(ruleId)
      await refreshAutomations()
      return session
    },
    [apiFor, pairedMachine, refreshAutomations],
  )

  // ---- Cloud device management (direct gateway API) ----

  const setDeviceKind = useCallback(
    async (id, kind) => {
      if (pairedMachine || !apiBase) return UNAVAILABLE()
      const response = await accountFetch({ api: apiBase, issuer }, `/devices/${encodeURIComponent(id)}`, {
        method: 'PATCH',
        body: { kind },
      })
      if (!response.ok) throw new Error(await readGatewayError(response))
      await refreshDevices()
    },
    [pairedMachine, apiBase, issuer, refreshDevices],
  )

  const removeDevice = useCallback(
    async (id) => {
      if (pairedMachine || !apiBase) return UNAVAILABLE()
      const response = await accountFetch({ api: apiBase, issuer }, `/devices/${encodeURIComponent(id)}`, {
        method: 'DELETE',
      })
      if (!response.ok) throw new Error(await readGatewayError(response))
      await refreshDevices()
    },
    [pairedMachine, apiBase, issuer, refreshDevices],
  )

  const createEnrollment = useCallback(async () => {
    if (pairedMachine || !apiBase) return UNAVAILABLE()
    const response = await accountFetch({ api: apiBase, issuer }, '/enrollments', {
      method: 'POST',
      body: {
        platform: 'linux',
        created_by_device: thisDeviceRef.current ?? null,
      },
    })
    if (!response.ok) throw new Error(await readGatewayError(response))
    return response.json()
  }, [pairedMachine, apiBase, issuer])

  // A chat that cannot be named yet is on no list, in the sidebar or elsewhere.
  const namedSessions = useMemo(
    () => listedChats(sessions, { open: sessionsAnswered, madeHere: (id) => madeChats.current.after(id, 0) }),
    [sessions, sessionsAnswered],
  )
  const lateList = useMemo(() => {
    if (!lateChats.size) return null
    const here = new Set(namedSessions.map((row) => row.id))
    return { ids: lateChats, loading: [...lateChats].filter((id) => !here.has(id)).length, show: showLateChats }
  }, [lateChats, namedSessions, showLateChats])

  const value = useMemo(
    () => ({
      api,
      connection,
      capabilities,
      capabilitiesByDevice,
      sessions: namedSessions,
      lateChats: lateList,
      machines,
      mcpServers,
      plugins,
      pluginCatalogPending: !pairedMachine && Boolean(machineId) && pluginCatalogPending,
      stagePlugin,
      installStagedPlugin,
      cancelStagedPlugin,
      setPluginEnabled,
      removePlugin,
      marketplaces,
      catalog,
      pluginsError,
      marketplacesError,
      refreshPlugins,
      refreshMarketplaces,
      addMarketplace,
      refreshMarketplace,
      setMarketplaceEnabled,
      removeMarketplace,
      automations,
      projects,
      machinesAnswered,
      sessionsAnswered,
      summariesError,
      missingSources,
      mcpServersAnswered,
      automationsAnswered,
      automationsError,
      projectsAnswered,
      projectsMachine,
      devicesAnswered,
      machineLoading,
      machineError,
      retryMachine,
      chatLoads,
      chats,
      reconnecting,
      watchChats,
      connect: NOOP,
      disconnect: NOOP,
      ensureChat,
      takeNewChat,
      createChat,
      modelsFor,
      refreshModels,
      endpointsFor,
      refreshEndpoints,
      endpointModelsFor,
      setChatEndpoint,
      ...modelConnections,
      cloud,
      devices,
      thisDevice,
      apiFor,
      commandsFor,
      commandsRev,
      filesFor,
      renameChat,
      regenerateTitle,
      titling,
      moveChat,
      switchChatApp,
      setNextApp,
      firstNameFor,
      capabilitiesFor,
      lastCapabilities,
      refreshCloud: refreshDevices,
      signInCloud: UNAVAILABLE,
      cancelCloudSignIn: NOOP,
      signOutCloud: onSignOut,
      setDeviceKind,
      removeDevice,
      createEnrollment,
      deleteChat,
      archived: unlisted,
      setChatArchived,
      takeSession,
      syncChat: UNAVAILABLE,
      sendPrompt,
      updateChatSettings,
      answerDecision,
      stopChat,
      stopTeam,
      stopTree,
      chatApi,
      teamAsk,
      answerTeamAsk,
      interruptChat,
      queueMessage,
      removeQueued,
      steerQueued,
      steerMessage,
      resumeQueue,
      goOnAfterLimit,
      resumeChat,
      wakeChat,
      refreshChat,
      createMachine: UNAVAILABLE,
      removeMachine: UNAVAILABLE,
      installHarness,
      updateHarness,
      checkAppUpdates,
      signIn,
      feedSignIn,
      stopSignIn,
      addMcpServer,
      removeMcpServer,
      setMcpServerEnabled,
      acknowledgeMcpServerKey,
      saveAutomation,
      removeAutomation,
      enableAutomation,
      runAutomation,
      addProject,
      removeProject,
      daemon: null,
      retryDaemon: NOOP,
      machineId,
      setMachineId,
    }),
    [
      api,
      connection,
      capabilities,
      capabilitiesByDevice,
      namedSessions,
      lateList,
      machines,
      mcpServers,
      plugins,
      pairedMachine,
      machineId,
      pluginCatalogPending,
      stagePlugin,
      installStagedPlugin,
      cancelStagedPlugin,
      setPluginEnabled,
      removePlugin,
      marketplaces,
      catalog,
      pluginsError,
      marketplacesError,
      refreshPlugins,
      refreshMarketplaces,
      addMarketplace,
      refreshMarketplace,
      setMarketplaceEnabled,
      removeMarketplace,
      automations,
      projects,
      machinesAnswered,
      sessionsAnswered,
      summariesError,
      missingSources,
      mcpServersAnswered,
      automationsAnswered,
      automationsError,
      projectsAnswered,
      projectsMachine,
      devicesAnswered,
      machineLoading,
      machineError,
      retryMachine,
      chatLoads,
      reconnecting,
      chats,
      watchChats,
      ensureChat,
      takeNewChat,
      createChat,
      modelsFor,
      refreshModels,
      endpointsFor,
      refreshEndpoints,
      endpointModelsFor,
      setChatEndpoint,
      modelConnections,
      cloud,
      devices,
      thisDevice,
      apiFor,
      commandsFor,
      commandsRev,
      filesFor,
      renameChat,
      regenerateTitle,
      titling,
      moveChat,
      switchChatApp,
      setNextApp,
      firstNameFor,
      capabilitiesFor,
      lastCapabilities,
      refreshDevices,
      onSignOut,
      setDeviceKind,
      removeDevice,
      createEnrollment,
      deleteChat,
      unlisted,
      setChatArchived,
      takeSession,
      sendPrompt,
      updateChatSettings,
      answerDecision,
      stopChat,
      stopTeam,
      stopTree,
      chatApi,
      teamAsk,
      answerTeamAsk,
      interruptChat,
      queueMessage,
      removeQueued,
      steerQueued,
      steerMessage,
      resumeQueue,
      goOnAfterLimit,
      resumeChat,
      wakeChat,
      refreshChat,
      installHarness,
      updateHarness,
      checkAppUpdates,
      signIn,
      feedSignIn,
      stopSignIn,
      addMcpServer,
      removeMcpServer,
      setMcpServerEnabled,
      acknowledgeMcpServerKey,
      saveAutomation,
      removeAutomation,
      enableAutomation,
      runAutomation,
      addProject,
      removeProject,
    ],
  )

  return <ConsoleContext.Provider value={value}>{children}</ConsoleContext.Provider>
}

export const useWebConsole = useConsole
