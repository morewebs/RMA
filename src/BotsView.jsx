// Bots: the place where you talk to them. The list is on the left, or the
// first screen on a phone; the conversation is the rest. The shell owns the
// address (`bots/<bot>/<chat>`) and this view decides what it shows, with the
// rules of bot-chats.js. Nothing here leads to New chat.
//
// Saving happens through `workspaceRef`, outside React state updaters.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { CaretDown, CaretLeft, Desktop } from '@phosphor-icons/react'
import BotConversation from './BotConversation.jsx'
import BotCreate from './BotCreate.jsx'
import BotDetails, { GroupDetails } from './BotDetails.jsx'
import BotFace from './BotFace.jsx'
import BotGroups from './BotGroups.jsx'
import BotImport from './BotImport.jsx'
import BotList, { GroupFace } from './BotList.jsx'
import BotQuestions, { FolderLimitNotice } from './BotQuestions.jsx'
import BotTemplateGallery from './BotTemplateGallery.jsx'
import PickerMenu from './PickerMenu.jsx'
import {
  OWN_MACHINE, botScreen, botStatus, botsView, conversationKey, conversationsOf, currentConversation, groupIdOf, groupKey, isBackgroundRun,
  isGroupKey, landingBot, movedOrder, neighbourBot, onMachine, orderBots, parseBotsView, placesOf, runTitle, runWord, screenView, sessionsById,
} from './bot-chats.js'
import { limitNotice } from './bot-folder-limit.js'
import { botsOn, rememberBots } from './bot-names.js'
import { changesRun, chatPermission } from './bot-run.js'
import { startersFor } from './bot-starters.js'
import {
  MAX_HANDOFF_HOPS, closeBotThread, countNeedsYou, createBotsClient, dismissBotSuggestion, loadLocalBotsState,
  promoteSuggestionToAutomation, replyToBotThread, saveLocalBotsState, slugifyBotId, toggleBotAutomation,
} from './bots.js'
import { openChanges } from './ChangesModal.jsx'
import { errorCopy } from './error-copy.js'
import { pickable } from './harness-manager.js'
import { harnessLabel } from './harness-names.js'
import { useShortcut } from './keyboard.jsx'
import { usePhoneLayout } from './phone-layout.js'
import { botPanelRequest } from './routines.js'
import { isMobile } from './platform.js'
import { useConsole } from './state/console.jsx'
import { isUnread } from './unread.js'
import { useBack } from './use-back.js'
import { chatRow, markBotSeen, useBotPlaces, useBotSeen, useLastLines } from './use-bot-desk.js'
import './bots.css'
import './bots-place.css'

const NONE = new Set()
const NO_ROWS = []
// A machine's bots as last read, so coming back shows them at once.
const lastRead = new Map()
const REREAD_AFTER = 500

function MachinePicker({ machines, machine, onMachine: choose }) {
  const [opener, setOpener] = useState(null)
  const current = machines.find((each) => each.id === machine) ?? machines[0]
  return (
    <div className="bp-machine">
      <button type="button" data-picker="bots-machine" aria-haspopup="listbox" aria-expanded={Boolean(opener)} title="Machine"
        onClick={(event) => setOpener(opener ? null : event.currentTarget)}>
        <Desktop size={14} aria-hidden="true" /><span className="pv">{current?.name}</span>
        {current && !current.online && <small>Offline</small>}
        <CaretDown size={11} aria-hidden="true" />
      </button>
      {opener && (
        <PickerMenu label="Machine" portal opener={opener} hideSearch={machines.length < 8} selectedId={current?.id ?? ''}
          items={machines.map(({ id, name, online }) => ({ id: id ?? '', name: online ? name : `${name} (offline)` }))}
          onChoose={(id) => { setOpener(null); choose(id || null) }} onClose={() => setOpener(null)} />
      )}
    </div>
  )
}

/// How long an address may name a chat no list carries before the bot's own
/// conversation takes its place.
const LISTED_WITHIN = 12_000

export default function BotsView({
  view = 'bots', onNavigate, onLeave, onBackInBots = null, sidebarTarget = null,
  machine = null, machines = NO_ROWS, onMachine: chooseMachine = null, shell = null, chatProps = null, chatReady = null,
  searchTarget = null, onShown = null, onOpenView = null,
}) {
  const consoleState = useConsole()
  const { api = null, sessions = NO_ROWS, chats = {}, archived = NONE, thisDevice = null, ensureChat, createChat, queueMessage } = consoleState ?? {}
  const answered = consoleState?.sessionsAnswered !== false
  const phone = usePhoneLayout()
  const allHarnesses = consoleState?.capabilities?.harnesses ?? NO_ROWS
  const defaultAppId = useMemo(() => allHarnesses.find(pickable)?.id ?? null, [allHarnesses])
  const place = machine ?? OWN_MACHINE

  // ---- the bots ----

  const client = useMemo(() => createBotsClient({ api }), [api])
  const vault = useMemo(() => ({ list: client.listSecretRefs, set: client.setSecret, remove: client.deleteSecret }), [client])
  const [workspace, setWorkspace] = useState(() => lastRead.get(place) ?? loadLocalBotsState())
  const [known, setKnown] = useState(() => lastRead.has(place))
  const workspaceRef = useRef(workspace)
  workspaceRef.current = workspace
  const [storageWarning, setStorageWarning] = useState(false)
  const [loadError, setLoadError] = useState(null)

  const commitWorkspace = useCallback((next, { saved = true, persistLocal = false } = {}) => {
    workspaceRef.current = next
    setWorkspace(next)
    lastRead.set(place, next)
    rememberBots(machine, next)
    setStorageWarning(persistLocal ? !saveLocalBotsState(next) : !saved)
  }, [machine, place])

  const saves = useRef(0)
  const read = useCallback(async () => {
    const before = saves.current
    try {
      const res = await client.list()
      // Something was saved meanwhile: this answer is from before it.
      if (saves.current !== before) return
      commitWorkspace(res.workspace)
      setLoadError(null)
    } catch (err) {
      setLoadError(errorCopy(err))
    } finally {
      setKnown(true)
    }
  }, [client, commitWorkspace])
  useEffect(() => { void read() }, [read])

  /// One saved change: its result becomes the workspace, its failure the one
  /// line above the conversation.
  const change = useCallback(async (save, { rethrow = false } = {}) => {
    saves.current += 1
    try {
      const res = await save(workspaceRef.current)
      commitWorkspace(res.workspace, { saved: res.saved })
      setLoadError(null)
      return res
    } catch (err) {
      if (rethrow) throw err
      setLoadError(errorCopy(err))
      return null
    }
  }, [commitWorkspace])

  const saveBundle = useCallback(async (bundle) => {
    const id = bundle.config.id
    const isNew = !workspaceRef.current.bots.some((bot) => bot.config.id === id)
    await change((current) => client.saveBot(bundle, current), { rethrow: true })
    if (isNew && bundle.preferences?.notify_level === 'muted') {
      try {
        await change((current) => client.updatePreferences(id, { notify_level: 'muted' }, current), { rethrow: true })
      } catch (err) {
        setLoadError(`Bot created, but notifications could not be muted. ${errorCopy(err)}`)
      }
    }
    if (isNew) onNavigate(botsView(id))
  }, [change, client, onNavigate])

  /// What a screen of the panel changed, over the bot as it is now: a choice
  /// saved a moment ago on another screen stays.
  const savePatch = useCallback(async (id, patch) => {
    const now = workspaceRef.current.bots.find((item) => item.config.id === id)
    if (!now) throw new Error('This bot was removed.')
    await saveBundle({ ...now, ...patch, config: { ...now.config, ...patch.config } })
    // The machine keeps the version before a change to its memory.
    if ('memory_md' in patch) await read()
  }, [saveBundle, read])

  const mutateBot = useCallback(async (botId, transform) => {
    const existing = workspaceRef.current.bots.find((item) => item.config.id === botId)
    const updated = existing && transform(existing)
    if (!updated || updated === existing) return
    try {
      await saveBundle(updated)
    } catch (err) {
      setLoadError(errorCopy(err))
    }
  }, [saveBundle])

  // ---- the chats ----

  const [places, keep] = useBotPlaces()
  const at = placesOf(places, place)
  const byId = useMemo(() => sessionsById(sessions), [sessions])
  const mine = useMemo(() => sessions.filter((session) => onMachine(session, machine, thisDevice)), [sessions, machine, thisDevice])
  const { bots, groups, pinned } = workspace
  const rows = useMemo(() => mine.filter((session) => !archived.has(session.id)).flatMap((session) => {
    const key = conversationKey(session, groups, byId)
    if (!key) return []
    const row = chatRow(session, chats[session.id])
    // Tidying its memory is nothing to read.
    return [{ ...row, key, ...(session.brief_mode === 'memory_upkeep' ? { updatedAt: 0 } : {}) }]
  }), [mine, archived, groups, byId, chats])
  const seen = useBotSeen(rows)

  const stamp = rows.reduce((newest, row) => Math.max(newest, row.updatedAt ?? 0), 0)
  const stampRead = useRef(null)
  useEffect(() => {
    if (stampRead.current === null || stamp === stampRead.current) { stampRead.current = stamp; return undefined }
    // A bot's chat moved: it may have asked something or changed its memory.
    const timer = setTimeout(() => { stampRead.current = stamp; void read() }, REREAD_AFTER)
    return () => clearTimeout(timer)
  }, [stamp, read])

  const talksOf = useCallback((key) => conversationsOf(key, { sessions: mine, groups, archived }), [mine, groups, archived])
  const ordered = useMemo(() => orderBots(bots, { pinned, order: at.order }), [bots, pinned, at.order])
  const crews = useMemo(() => {
    const ids = new Map(bots.map((bot) => [bot.config.id, bot]))
    return groups.map((group) => ({ group, key: groupKey(group.id), members: group.bot_ids.map((id) => ids.get(id)).filter(Boolean) }))
  }, [bots, groups])
  const [showHidden, setShowHidden] = useState(false)
  const isHidden = (bot) => Boolean(bot.preferences?.hidden)
  const isPinned = (bot) => pinned.includes(bot.config.id) || bot.preferences?.pinned === true
  const listed = ordered.filter((bot) => showHidden || !isHidden(bot))
  const hiddenCount = ordered.filter(isHidden).length

  // ---- what the address shows ----

  const screen = botScreen(view)
  const route = screen ? { bot: null, chat: null } : parseBotsView(view) ?? { bot: null, chat: null }
  const none = known && !loadError && !ordered.length
  const creating = screen === 'new' || (none && !screen && !route.chat)
  const key = route.bot
  const bot = key && !isGroupKey(key) ? bots.find((each) => each.config.id === key && each.config.deleted_at == null) ?? null : null
  const crew = isGroupKey(key) ? crews.find((each) => each.group.id === groupIdOf(key) && each.members.length) ?? null : null
  const exists = Boolean(bot || crew)
  const linked = route.chat ? byId.get(route.chat) ?? null : null
  const deleted = known && !loadError && Boolean(linked) && !exists
  const talks = useMemo(() => (key ? talksOf(key) : { talks: NO_ROWS, runs: NO_ROWS }), [key, talksOf])
  const kept = key ? at.chats[key] ?? null : null
  const current = exists ? currentConversation(key, talks, kept) : null
  // A chat made a moment ago has its record before any list carries it.
  const shownId = linked?.id ?? current?.id ?? (exists && kept?.chat && chats[kept.chat] && !archived.has(kept.chat) ? kept.chat : null)
  const shown = shownId ? byId.get(shownId) ?? null : null
  const chat = shownId ? chats[shownId] ?? null : null
  const isTalk = Boolean(shown) && !shown.parent?.chat && !isBackgroundRun(shown) && conversationKey(shown, groups) === key

  const keys = useMemo(() => [...listed.map((each) => each.config.id), ...crews.map((each) => each.key)], [listed, crews])
  // A run started a moment ago is in no list yet: the web console reads them
  // every few seconds. Only a chat still missing after that is let go.
  const unlisted = known && answered && route.chat && !linked && !chats[route.chat] ? route.chat : null
  const [strayed, setStrayed] = useState(null)
  useEffect(() => {
    setStrayed(null)
    if (!unlisted) return undefined
    const timer = setTimeout(() => setStrayed(unlisted), LISTED_WITHIN)
    return () => clearTimeout(timer)
  }, [unlisted])
  const toBots = useCallback(() => onNavigate(botsView(), { replace: true }), [onNavigate])
  useEffect(() => {
    if (!known || screen || searchTarget?.record) return
    if (!key) {
      const landing = phone ? null : landingBot(keys, at.last)
      if (landing) onNavigate(botsView(landing), { replace: true })
    } else if (route.chat && !linked) {
      if (strayed === route.chat) onNavigate(botsView(key), { replace: true })
    } else if (linked && exists && conversationKey(linked, groups, byId) !== key) {
      // Reached through one of its bots, or its group was removed since.
      onNavigate(botsView(conversationKey(linked, groups, byId), linked.id), { replace: true })
    } else if (!exists && !linked && !loadError) toBots()
  }, [known, screen, searchTarget, key, route.chat, linked, exists, strayed, phone, keys, at.last, groups, byId, loadError, onNavigate, toBots])

  // Search names a bot by its record.
  const wanted = searchTarget?.record ?? null
  useEffect(() => {
    if (wanted && known) onNavigate(bots.some((each) => each.config.id === wanted) ? botsView(wanted) : botsView(), { replace: true })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [searchTarget, known])

  // An earlier conversation that is opened becomes the one the bot is on. A
  // run is only looked at.
  useEffect(() => {
    if (!exists) return
    if (isTalk && linked && kept?.chat !== linked.id) keep(place, { chats: { [key]: { chat: linked.id } } })
    if (at.last !== key) keep(place, { last: key })
  }, [exists, isTalk, linked, kept?.chat, key, at.last, keep, place])

  useEffect(() => {
    if (shown && !chat) ensureChat?.(shown)
  }, [shown, chat, ensureChat])
  useEffect(() => { onShown?.(shownId) }, [shownId, onShown])
  useEffect(() => () => onShown?.(null), [onShown])

  // Looking at a bot is having seen it, for as long as the window is in front.
  const [front, setFront] = useState(() => !document.hidden)
  useEffect(() => {
    const look = () => setFront(!document.hidden)
    document.addEventListener('visibilitychange', look)
    return () => document.removeEventListener('visibilitychange', look)
  }, [])
  useEffect(() => {
    if (!front || !exists) return
    const unread = rows.filter((row) => row.key === key && isUnread(seen, row))
    if (unread.length) markBotSeen(unread)
  }, [front, exists, rows, key, seen])

  // ---- the list ----

  const newest = new Map([...listed.map((each) => each.config.id), ...crews.map((each) => each.key)].map((id) => {
    const all = talksOf(id)
    return [id, currentConversation(id, all, at.chats[id]) ?? (at.chats[id]?.fresh ? null : all.runs[0] ?? null)]
  }))
  const lineOf = useLastLines([...newest.values()].filter(Boolean), chats, consoleState.apiFor, thisDevice)
  const statusOf = (id, extra) => botStatus({ rows: rows.filter((row) => row.key === id), seen, ...extra })
  const botRows = listed.map((each) => {
    const { config } = each
    const talk = newest.get(config.id)
    return {
      key: config.id, name: config.name, pinned: isPinned(each), paused: config.paused, hidden: isHidden(each), dim: isHidden(each),
      line: (talk && lineOf(talk.id)) || config.title || 'No messages yet',
      status: statusOf(config.id, { questions: countNeedsYou(each), paused: config.paused || !config.enabled }),
      face: <BotFace botId={config.id} avatar={config.avatar} dim={config.paused || !config.enabled} />,
      app: config.backend ? null : config.harness_id, appName: harnessLabel(config.harness_id, allHarnesses),
      words: `${config.name} ${config.handle} ${config.title ?? ''}`,
    }
  })
  const groupRows = crews.filter((each) => each.members.length).map(({ group, key: id, members }) => ({
    key: id, name: group.name, line: (newest.get(id) && lineOf(newest.get(id).id)) || members.map((each) => each.config.name).join(', '),
    status: statusOf(id), face: <GroupFace bots={members} />, words: `${group.name} ${members.map((each) => each.config.name).join(' ')}`,
  }))

  const open = useCallback((id) => {
    // The way back from a run, and a second press on the open row.
    onNavigate(botsView(id))
  }, [onNavigate])
  const step = (by) => () => {
    const next = neighbourBot(keys, key, by)
    if (next) open(next)
  }
  useShortcut('next-chat', step(1))
  useShortcut('prev-chat', step(-1))

  const setPreference = (id, name) => {
    const target = workspaceRef.current.bots.find((each) => each.config.id === id)
    if (target) void change((now) => client.updatePreferences(id, { [name]: !(name === 'pinned' ? isPinned(target) : isHidden(target)) }, now))
  }
  const togglePin = (id) => setPreference(id, 'pinned')
  const toggleHide = (id) => setPreference(id, 'hidden')
  const togglePause = (id) => mutateBot(id, (bundle) => ({ ...bundle, config: { ...bundle.config, paused: !bundle.config.paused } }))
  const reorder = (from, to) => {
    const order = movedOrder(ordered.map((each) => each.config.id), from, to)
    if (order) keep(place, { order })
  }

  // ---- making and changing bots ----

  const [importing, setImporting] = useState(false)
  const existingIds = useMemo(() => bots.map((each) => each.config.id), [bots])
  const openImport = () => setImporting(true)
  // A template opens the same create screen with its name and face filled in.
  const [template, setTemplate] = useState(null)
  const openFromTemplate = (chosen) => {
    setTemplate(chosen)
    onNavigate(screenView('new'))
  }
  useEffect(() => { if (!creating && screen !== 'templates') setTemplate(null) }, [creating, screen])
  const deleteBot = async (id) => {
    if (await change((now) => client.deleteBot(id, now))) toBots()
  }
  const duplicate = async (id) => {
    const res = await change((now) => client.duplicateBot(id, {}, now))
    if (res?.bot?.config?.id) open(res.bot.config.id)
  }
  const saveGroup = async ({ name, bot_ids }) => {
    const id = slugifyBotId(`${name}-${workspaceRef.current.groups.length + 1}`)
    const saved = await change((now) => client.saveGroup({ id, name, bot_ids, note: `Shared bot channel (max ${MAX_HANDOFF_HOPS} handoff hops)` }, now))
    if (saved) open(groupKey(id))
    return Boolean(saved)
  }
  const deleteGroup = async (id) => {
    if (await change((now) => client.deleteGroup(id, now)) && key === groupKey(id)) toBots()
  }

  // ---- the conversation ----

  const [panel, setPanel] = useState(null)
  // Another place can ask for one screen of a bot's panel (its routines, from
  // Automations). It opens with the bot.
  const wantedPanel = useRef(null)
  const [panelAsked, setPanelAsked] = useState(0)
  useEffect(() => {
    const show = (asked) => { wantedPanel.current = asked; setPanelAsked((count) => count + 1) }
    const held = botPanelRequest.take()
    if (held) show(held)
    return botPanelRequest.follow(show)
  }, [])
  useEffect(() => setPanel((now) => (now?.of === key ? now : null)), [key])
  useEffect(() => {
    if (wantedPanel.current?.bot !== key) return
    setPanel({ section: wantedPanel.current.section, of: key })
    wantedPanel.current = null
  }, [key, panelAsked])
  const showPanel = (isOpen) => setPanel(isOpen ? { section: null } : null)
  const inTalk = Boolean(key || creating || screen)
  const backInBots = useCallback(() => (onBackInBots ? onBackInBots() : onNavigate(botsView(), { replace: true })), [onBackInBots, onNavigate])
  // The phone app adds a Back step for every view on its own.
  const steps = phone && !isMobile
  useBack(steps, onLeave)
  useBack(steps && inTalk && !none, backInBots)
  useBack(phone && Boolean(panel), () => setPanel(null))
  // A screen two steps in goes back to the one before it.
  const stepsIn = panel?.section?.split('/') ?? NO_ROWS
  useBack(phone && stepsIn.length > 0, () => setPanel({ section: null }))
  useBack(phone && stepsIn.length > 1, () => setPanel({ section: stepsIn[0] }))

  const lead = bot ?? crew?.members[0] ?? null
  const cfg = lead?.config ?? null
  // What a bot runs on is the bot's, wherever it is picked. A group has none
  // of its own: a pick there is for the conversation it starts.
  const [crewRun, setCrewRun] = useState(null)
  const runCfg = crew && crewRun?.key === key ? { ...cfg, ...crewRun } : cfg
  const saveRun = (patch) => bot && mutateBot(bot.config.id, (bundle) => (
    bundle.config.backend || !changesRun(bundle.config, patch) ? bundle : { ...bundle, config: { ...bundle.config, ...patch } }))
  const lost = deleted ? botsOn(machine).bots?.[key] : null
  const name = bot?.config.name ?? crew?.group.name ?? lost?.name ?? key ?? ''
  const face = crew ? <GroupFace bots={crew.members} /> : <BotFace botId={key ?? ''} avatar={bot?.config.avatar ?? lost?.avatar} dim={deleted || bot?.config.paused} />
  const status = exists ? statusOf(key, bot ? { questions: countNeedsYou(bot), paused: bot.config.paused || !bot.config.enabled } : {}) : null
  const online = machines.find((each) => each.id === machine)?.online !== false
  // In a group, one limited bot limits all of it.
  const limits = (bot ? [bot] : crew?.members ?? NO_ROWS).map(({ config }) => {
    const notice = limitNotice(config, allHarnesses.find((app) => app.id === config.harness_id), harnessLabel(config.harness_id, allHarnesses) || config.harness_id, Boolean(config.backend && config.backend.kind !== 'local_app'), Boolean(crew))
    const answer = (isolated_computer) => mutateBot(config.id, (bundle) => ({ ...bundle, config: { ...bundle.config, isolated_computer, folder_limit_answered: true } }))
    return notice && <FolderLimitNotice key={config.id} {...notice} onKeep={() => answer(true)} onTurnOff={() => answer(false)} />
  }).filter(Boolean)
  const questions = bot && (
    <BotQuestions bot={bot}
      onRespondQuestion={(id, question, reply) => change((now) => client.respondQuestion(id, question, reply, now))}
      onDismissQuestion={(id, question) => change((now) => client.dismissQuestion(id, question, now))}
      onReplyThread={(id, thread, text) => mutateBot(id, (bundle) => replyToBotThread(bundle, thread, text))}
      onCloseThread={(id, thread) => mutateBot(id, (bundle) => closeBotThread(bundle, thread))} />
  )
  const cards = (bot || limits.length > 0) && <>{limits}{questions}</>
  const startFresh = () => {
    keep(place, { chats: { [key]: { fresh: true } } })
    if (route.chat) onNavigate(botsView(key), { replace: true })
  }
  const start = exists && {
    composerKey: `bots:${place}:${key}`,
    name,
    line: `What should ${name} help you with?`,
    face,
    config: runCfg,
    machine,
    starters: crew ? NO_ROWS : startersFor(key),
    disabled: online ? null : 'This machine is offline',
    onRun: crew ? (patch) => setCrewRun({ ...crewRun, ...patch, key }) : saveRun,
    // `run`: what the message itself changed about this run (/model).
    create: (text, { run: said = null, ...options }) => {
      const runs = said ? { ...runCfg, ...said } : runCfg
      return createChat(text, null, runs.harness_id, runs.model ?? null, null, runs.effort ?? null, chatPermission(runs.permission_mode, allHarnesses.find((app) => app.id === runs.harness_id)), {
        ...options,
        deviceId: machine,
        synced: Boolean(shell?.synced) || Boolean(machine),
        endpointId: runs.default_model_connection_id ?? null,
        appAccountId: runs.app_account_id ?? null,
        botId: cfg.id,
        ...(crew ? { participantBotIds: crew.members.map((each) => each.config.id) } : {}),
      })
    },
    follow: queueMessage,
    onCreated: (id) => keep(place, { chats: { [key]: { chat: id } } }),
  }
  const aside = deleted ? 'Deleted' : shown && !isTalk ? (isBackgroundRun(shown) ? `${runWord(shown)}: ${runTitle(shown)}` : shown.title || 'Worker') : null
  const openChat = (id) => {
    if (phone) setPanel(null)
    onNavigate(botsView(key, id))
  }
  const earlier = talks.talks.filter((session) => session.id !== (isTalk ? shownId : current?.id))

  const renderPanel = (closePanel, { onCanvas }) => (crew ? (
    <GroupDetails group={crew.group} members={crew.members} earlier={earlier} runs={talks.runs} activeId={shownId}
      onClose={closePanel} onOpenBot={open} onOpenChat={openChat} onDeleteGroup={deleteGroup} />
  ) : bot && (
    <BotDetails bot={bot} status={status} chat={chat} earlier={earlier} runs={talks.runs} activeId={shownId} allBots={bots}
      harnesses={allHarnesses} machine={machine} projects={consoleState.projects ?? NO_ROWS} api={api} section={panel?.section ?? null}
      onSection={(section) => setPanel({ section })} onClose={closePanel} onOpenChat={openChat}
      onSave={(patch) => savePatch(bot.config.id, patch)} vault={vault} onTestServer={client.testConnection}
      onChanges={() => openChanges(shownId)} onCanvas={onCanvas} onAutomations={onOpenView ? () => onOpenView('automations') : null}
      onDuplicate={duplicate} onToggleHide={toggleHide} onDelete={deleteBot}
      onResetMemory={(id) => change((now) => client.resetMemory(id, now))}
      onUndoMemory={async (id, snapshotId = null) => { await change((now) => client.undoMemory(id, now, { snapshotId }), { rethrow: true }); await read() }}
      onToggleAutomation={(id, automation) => mutateBot(id, (bundle) => toggleBotAutomation(bundle, automation))}
      onPromoteSuggestion={(id, item) => mutateBot(id, (bundle) => promoteSuggestionToAutomation(bundle, item))}
      onDismissSuggestion={(id, item) => mutateBot(id, (bundle) => dismissBotSuggestion(bundle, item))}
      onSaveGuardRules={(id, rules) => change((now) => client.saveGuardRules(id, rules, now), { rethrow: true })}
      onListBoundaries={client.listBoundaries} onSaveBoundaries={client.saveBoundaries} onTranslateBoundary={client.translateBoundary}
      onCheckWhatIf={client.checkWhatIf} onExportAuditCsv={client.exportAuditCsv} />
  ))

  const banner = loadError ?? (storageWarning ? 'Could not write bots workspace to local storage. Changes stay only for this session.' : null)
  const list = (
    <BotList target={phone ? null : sidebarTarget} bots={botRows} groups={groupRows} active={key} screen={creating ? 'new' : screen}
      pending={!known && !botRows.length} hiddenCount={hiddenCount} showHidden={showHidden} onShowHidden={setShowHidden}
      onOpen={open} onScreen={(next) => onNavigate(screenView(next))} onImport={openImport} onBack={onLeave}
      onReorder={reorder} onPin={togglePin} onPause={togglePause} onHide={toggleHide}
      machinePicker={machines.length > 1 && chooseMachine ? <MachinePicker machines={machines} machine={machine} onMachine={chooseMachine} /> : null} />
  )
  const page = (title, body) => (
    <div className="bp-page">
      {phone && (
        <header className="bp-head">
          <button type="button" className="bp-icon" aria-label={none ? 'Back to chats' : 'Back to bots'} title="Back" onClick={none ? onLeave : backInBots}>
            <CaretLeft size={18} aria-hidden="true" />
          </button>
          <strong>{title}</strong>
        </header>
      )}
      {banner && <p className="bp-banner" role="alert"><span>{banner}</span></p>}
      <div className="bp-page-body">{body}</div>
    </div>
  )

  return (
    <div className="bots-view bp-view" data-own-head="">
      {(!phone || !inTalk) && (phone || sidebarTarget) && list}
      {creating ? page('New bot', (
        <BotCreate key={`${place}:${template?.id ?? ''}`} existingIds={existingIds} apps={allHarnesses} machine={machine} template={template} phone={phone}
          onCreate={saveBundle} onTemplates={() => onNavigate(screenView('templates'))} onImport={openImport} />
      )) : screen === 'templates' ? page('Templates', (
        <div className="bp-screen bp-templates"><h2>Templates</h2><BotTemplateGallery onUseTemplate={openFromTemplate} /></div>
      )) : screen === 'groups' ? page('Groups', (
        <BotGroups bots={ordered} groups={groups} onSaveGroup={saveGroup} onDeleteGroup={deleteGroup}
          onOpen={(id) => open(groupKey(id))} onNewBot={() => onNavigate(screenView('new'))} />
      )) : exists || deleted ? (
        <BotConversation key={key} name={name} face={face} status={status} deleted={deleted} aside={aside} phone={phone}
          chat={chat && (chatReady?.(shownId) ?? true) ? chat : null} loading={Boolean(shownId)}
          cards={cards} start={start} onRun={bot && isTalk ? saveRun : null} shell={shell?.value ?? null} chatProps={chat ? chatProps?.(chat) : null}
          onBack={backInBots} onReturn={() => open(key)}
          canStartFresh={exists && isTalk} onStartFresh={startFresh}
          pinned={bot ? isPinned(bot) : false} paused={Boolean(bot?.config.paused)}
          onPin={bot ? () => togglePin(key) : null} onPause={bot ? () => togglePause(key) : null}
          panel={renderPanel} panelOpen={Boolean(panel)} onPanel={showPanel}
          banner={banner} onDismissBanner={() => { setLoadError(null); setStorageWarning(false) }} />
      ) : !phone && known && loadError ? page('Bots', (
        <div className="bp-empty"><p>Your bots could not be read.</p><button type="button" className="bt-btn bt-btn--sm" onClick={read}>Try again</button></div>
      )) : phone && banner && !inTalk ? <p className="bp-banner" role="alert"><span>{banner}</span></p> : null}

      {importing && <BotImport harnessId={defaultAppId ?? 'claude'} existingIds={existingIds} onImport={saveBundle} onClose={() => setImporting(false)} />}
    </div>
  )
}
