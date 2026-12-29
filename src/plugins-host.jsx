// The JavaScript plugin runtime, the console's half. An enabled JS plugin's
// pages run in frames this module makes - a hidden one for a plugin that
// puts buttons in the composer, one for each open view - and every call a
// frame makes is answered here (plugin-calls.js), checked first against the
// install record the user approved: its powers and its contributions, never
// the plugin's files as they are now.
//
// A frame is sandboxed to scripts alone (FRAME_SANDBOX), so it can read
// nothing of the console - not its storage, not the daemon token - and
// reaches it only by postMessage. A message counts only from a frame this
// module made: the very window, with the opaque origin every such frame has
// (frameOf). The frame never gets the token: the console makes each daemon
// request itself and hands back only the answer.

import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useConsole } from './state/console.jsx'
import { isMac, useKeyboard } from './keyboard.jsx'
import { CATALOG, actionForCombo, comboFromEvent } from './shortcuts.js'
import { addAttachment } from './attachments.js'
import { haptic } from './haptics.js'
import { usePhoneLayout } from './phone-layout.js'
import { passDrag } from './phone/passed-drag.js'
import { measureLayout, sameLayout } from './plugin-layout.js'
import { PluginGlyph } from './plugin-icons.jsx'
import ContextMenu from './ContextMenu.jsx'
import {
  FRAME_SANDBOX,
  PAGE_RUNTIMES,
  backgroundEntries,
  backgroundKey,
  contributionsOf,
  displayName,
  frameAllow,
  frameDocument,
  frameOf,
  heldVersion,
  inputBusy,
  inputPage,
  keyPassesUp,
  parseViewKey,
  ridesProject,
  viewKey,
  withDefaults,
} from './plugin-runtime.js'
import { answerCall, composerGrants, dropGrants, forgetComposer, grantClick, makeCalls, settingsView } from './plugin-calls.js'
import { needsVoiceServer } from './models/voice.js'
import Toasts from './Toasts.jsx'
import { toastStore } from './toasts.js'
import { BuiltInBackgrounds, builtInPlugins, useBuiltInSwitches } from './features/built-in-host.jsx'
import './plugin-ui.css'

const PluginContext = createContext(null)

// The app's colors and type, handed to every frame as CSS variables of the
// same names, so a plugin's page can wear the app's look.
const THEME_TOKENS = [
  '--bg-app',
  '--bg-side',
  '--bg-hover',
  '--bg-active',
  '--line',
  '--text-1',
  '--text-2',
  '--text-3',
  '--accent',
  '--green',
  '--dot-idle',
  '--radius',
  '--font-sans',
]

const TOAST_MS = 6000
const MAX_TOASTS = 3

const reduceMotionNow = () =>
  typeof document !== 'undefined' &&
  (document.documentElement.hasAttribute('data-reduce-motion') ||
    window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true)

function themeTokens() {
  const style = getComputedStyle(document.documentElement)
  return Object.fromEntries(THEME_TOKENS.map((name) => [name, style.getPropertyValue(name).trim()]).filter(([, v]) => v))
}

const BACKGROUND = { kind: 'background', view: null }

const isView = (frame) => frame?.place.kind === 'view'

// The view itself, not the new version drawing unseen behind it.
const onScreen = (frame) =>
  isView(frame) && document.visibilityState === 'visible' && frame.el.isConnected && getComputedStyle(frame.el).visibility !== 'hidden' && frame.el.getClientRects().length > 0

// Where a sheet opens with a pointer: at the press in the view, or at the
// plugin's button in the composer.
function sheetPlace(frame, at, button) {
  if (!isView(frame)) {
    const box = button?.isConnected ? button.getBoundingClientRect() : null
    return box?.width ? { anchor: button } : { x: window.innerWidth / 2, y: window.innerHeight / 2 }
  }
  const box = frame.el.getBoundingClientRect()
  const within = (value, size) => (Number.isFinite(value) ? Math.min(size, Math.max(0, value)) : size / 2)
  return { x: box.left + within(at?.x, box.width), y: box.top + within(at?.y, box.height) }
}

// How long a new version's page has to draw before it takes over regardless,
// and how often a user still in the old one is looked for again.
const SETTLE_MS = 10_000
const IN_USE_MS = 1000

export function PluginProvider({ children }) {
  const { api, plugins, connectionsFor } = useConsole()
  const keyboard = useKeyboard()
  const phone = usePhoneLayout()
  // A phone nests a second host for another Machine; the outer one draws the cards.
  const outer = useContext(PluginContext)
  const [inputStates, setInputStates] = useState({})
  // Plugins whose hidden frame is up: each one whose composer button was
  // clicked once. A plugin costs nothing until then.
  const [awake, setAwake] = useState(() => new Set())
  // The project each plugin view was opened in this session (null: none),
  // by view key. A project's plugin's view shows only where it was opened
  // from its project - never from a stale hash or history entry alone.
  const [openedFor, setOpenedFor] = useState(() => new Map())
  const noteOpened = useCallback((key, projectId) => {
    setOpenedFor((current) => {
      if (current.get(key) === (projectId ?? null)) return current
      const next = new Map(current)
      next.set(key, projectId ?? null)
      return next
    })
  }, [])

  const framesRef = useRef(new Map())
  const frameCacheRef = useRef(new WeakMap())
  const grantsRef = useRef(composerGrants())
  const clicksRef = useRef([])
  const navRef = useRef({ openView: null, openSettings: null, openModels: null })
  // A nested host has no pages of its own: the app's Settings show the same machine.
  const outerSettings = outer?.openSettings
  const openSettings = useCallback(
    (pluginId, section) => (navRef.current.openSettings ?? outerSettings)?.(pluginId, section),
    [outerSettings],
  )
  const heldRef = useRef(new Map())
  // The one sheet a plugin has open, and the button each plugin was last clicked at.
  const [sheet, setSheet] = useState(null)
  const sheetRef = useRef(null)
  const buttonRef = useRef(new Map())
  const answerSheet = useCallback((asked, id) => {
    asked.answer(id)
    if (sheetRef.current !== asked) return
    sheetRef.current = null
    setSheet(null)
  }, [])

  // Every frame boots from the same small page (the policy and the bridge);
  // the bridge then asks for the plugin's own.
  const frameSrc = useMemo(
    () => URL.createObjectURL(new Blob([frameDocument(window.location.origin, import.meta.env?.BASE_URL ?? '/')], { type: 'text/html' })),
    [],
  )

  const installed = plugins?.installed ?? null
  // The plugins that ship with RMA (src/features/<id>/plugin.js): no daemon
  // lists them, and they run in the console itself.
  const switches = useBuiltInSwitches()
  const builtIns = useMemo(() => builtInPlugins(switches), [switches])

  // Each installed plugin: its record, what it contributes (from the
  // record), its name as people read it. Only a JavaScript or process
  // plugin's pages run here; every plugin's settings are set here.
  const allRecords = useMemo(
    () => (installed ?? []).map((plugin) => ({ plugin, ui: contributionsOf(plugin), name: displayName(plugin) })),
    [installed],
  )
  const records = useMemo(
    () => new Map(allRecords.filter((r) => PAGE_RUNTIMES.has(r.plugin.runtime)).map((r) => [r.plugin.id, r])),
    [allRecords],
  )

  // The ones that run here: enabled.
  const running = useMemo(() => [...records.values()].filter((r) => r.plugin.enabled), [records])

  // Every view and composer button, each with its plugin's record so a
  // surface can keep a project's plugin to that project's chats.
  const views = useMemo(
    () =>
      running.flatMap((r) =>
        r.ui.views.map((v) => ({
          key: viewKey(r.plugin.id, v.id),
          pluginId: r.plugin.id,
          plugin: r.plugin,
          viewId: v.id,
          title: v.title,
          icon: v.icon,
          pluginName: r.name,
        })),
      ),
    [running],
  )

  const inputs = useMemo(
    () => running.flatMap((r) => r.ui.inputs.map((input) => ({ pluginId: r.plugin.id, plugin: r.plugin, pluginName: r.name, input }))),
    [running],
  )

  // Settings belong to every installed plugin that declares them, on or
  // off: a plugin is set up before it is turned on as often as after.
  const settingsPlugins = useMemo(() => allRecords.filter((r) => r.ui.settings.length > 0), [allRecords])

  const backgroundFrames = useMemo(
    () =>
      running.flatMap((r) =>
        backgroundEntries(r.ui)
          .map((entry) => ({ key: backgroundKey(r.plugin.id, entry), pluginId: r.plugin.id, entry, record: r }))
          .filter((item) => awake.has(item.key)),
      ),
    [running, awake],
  )

  // A plugin turned off or removed: its frames go (they unmount with their
  // records), and so do its composer grants and button states.
  useEffect(() => {
    const live = new Set(running.map((r) => r.plugin.id))
    const liveBg = new Set(
      running.flatMap((r) => backgroundEntries(r.ui).map((entry) => backgroundKey(r.plugin.id, entry))),
    )
    dropGrants(grantsRef.current, live)
    setInputStates((current) => {
      const keys = Object.keys(current).filter((k) => !live.has(k.slice(0, k.lastIndexOf('/'))))
      if (!keys.length) return current
      const next = { ...current }
      for (const k of keys) delete next[k]
      return next
    })
    setAwake((current) => {
      const kept = [...current].filter((key) => liveBg.has(key))
      return kept.length === current.size ? current : new Set(kept)
    })
  }, [running])

  // ---- notes in the app ----

  const toast = useCallback((pluginName, text) => {
    toastStore.push({ kind: 'plugin', group: 'plugin', groupLimit: MAX_TOASTS, from: pluginName, title: text, duration: TOAST_MS })
  }, [])

  // ---- frames ----

  const post = (frame, message, transfer) => {
    try {
      frame.win.postMessage({ openremote: 1, ...message }, '*', transfer ?? [])
    } catch {
      /* the frame went away mid-answer */
    }
  }

  const postEvent = (frame, type, detail) => {
    if (!frame.booted) frame.queue.push({ type, detail })
    else post(frame, { kind: 'event', type, detail })
  }

  // A layout goes out at once, booted or not: the page takes it as it builds.
  const tellLayout = (frame) => {
    const layout = measureLayout(isView(frame) ? frame.el : null, live.current.phone)
    if (sameLayout(layout, frame.layout)) return
    frame.layout = layout
    post(frame, { kind: 'event', type: 'layout', detail: layout })
  }

  // Clicks wait for their button's hidden frame: it comes up on the first
  // click and hears every click for that entry page from then on.
  const deliverClicks = () => {
    const waiting = []
    for (const click of clicksRef.current) {
      const frame = [...framesRef.current.values()].find(
        (f) =>
          f.pluginId === click.pluginId &&
          f.place.kind === 'background' &&
          (f.place.entry ?? null) === (click.entry ?? null),
      )
      if (frame) postEvent(frame, 'composer.click', click.detail)
      else waiting.push(click)
    }
    clicksRef.current = waiting
  }

  const registerFrame = useCallback((iframe, { pluginId, place, onSettled }) => {
    const win = iframe.contentWindow
    if (!win) return undefined
    // React can replay the layout effect before a new iframe has booted.
    // Its first click is already queued in this frame, so reuse that queue
    // rather than consuming the click into a record that is then discarded.
    const cached = frameCacheRef.current.get(win)
    const frame =
      cached?.pluginId === pluginId &&
      cached.place.kind === place.kind &&
      cached.place.view === place.view &&
      (cached.place.entry ?? null) === (place.entry ?? null)
        ? cached
        : { win, el: iframe, pluginId, place, booted: false, queue: [] }
    frame.onSettled = onSettled
    frameCacheRef.current.set(win, frame)
    framesRef.current.set(win, frame)
    if (place.kind === 'background') deliverClicks()
    const sizes = place.kind === 'view' && typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => tellLayout(frame)) : null
    sizes?.observe(iframe)
    return () => {
      sizes?.disconnect()
      if (frame.dragging) passDrag(iframe, { phase: 'cancel' })
      frame.dragging = false
      if (sheetRef.current?.frame === frame) answerSheet(sheetRef.current, null)
      if (framesRef.current.get(win) === frame) framesRef.current.delete(win)
    }
    // deliverClicks and tellLayout read refs only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // The newest console state, for answers that arrive after a render.
  const live = useRef({})
  live.current = { api, records, toast, connectionsFor, phone, bindings: keyboard?.bindings ?? {} }

  const callsRef = useRef(null)
  if (!callsRef.current) {
    callsRef.current = makeCalls({
      api: () => live.current.api,
      toast: (name, text) => live.current.toast(name, text),
      // A plugin opens its own view where the user is: the front project,
      // as the sidebar's tile records it. A project's plugin opening its
      // view from another project gets the note, not the view.
      openView: (key) => {
        noteOpened(key, navRef.current.frontProject?.() ?? null)
        navRef.current.openView?.(key)
      },
      openSettings: (pluginId) => openSettings(pluginId),
      connectModels: async (kind) => {
        const { openModels } = navRef.current
        if (!openModels) throw new Error('Open Models in RMA to choose a voice model.')
        openModels({ kind, connect: await needsVoiceServer(live.current.api, kind, live.current.connectionsFor) })
      },
      setInputState: (key, state) => setInputStates((current) => ({ ...current, [key]: state })),
      attach: (item, key) => addAttachment(item, key),
      haptic,
      shown: onScreen,
      focused: (frame) => onScreen(frame) && document.activeElement === frame.el,
      openSheet: ({ title, items, record, frame, at }) =>
        new Promise((answer) => {
          if (sheetRef.current) answerSheet(sheetRef.current, null)
          const asked = { frame, items, answer, place: sheetPlace(frame, at, buttonRef.current.get(record.plugin.id)), title: title ? `${title} (${record.name} plugin)` : `${record.name} plugin` }
          sheetRef.current = asked
          setSheet(asked)
        }),
      grants: grantsRef.current,
    })
  }

  const boot = (frame) => {
    const record = live.current.records.get(frame.pluginId)
    if (!record || !record.plugin.enabled) return
    const entry =
      frame.place.kind === 'view'
        ? record.ui.views.find((v) => v.id === frame.place.view)?.entry
        : frame.place.entry ?? record.ui.inputs[0]?.entry ?? record.ui.entry
    frame.layout = measureLayout(isView(frame) ? frame.el : null, live.current.phone)
    post(frame, {
      kind: 'boot',
      plugin: {
        id: record.plugin.id,
        name: record.name,
        version: record.plugin.version ?? null,
        powers: record.plugin.powers ?? [],
      },
      place: frame.place,
      entry: entry ? { path: entry } : null,
      error: entry ? null : `${record.name} names no page for this place.`,
      theme: themeTokens(),
      colorScheme: document.documentElement.dataset.theme,
      reduceMotion: reduceMotionNow(),
      layout: frame.layout,
    })
  }

  // The one listener for every frame's messages.
  const onMessageRef = useRef(null)
  onMessageRef.current = async (event) => {
    const frame = frameOf(event, framesRef.current)
    if (!frame) return
    const message = event.data
    const record = live.current.records.get(frame.pluginId)
    const who = record?.name ?? frame.pluginId
    if (message.kind === 'ready') {
      // A page that says hello is a fresh one (the first, or the plugin
      // reloaded its frame): it boots, and events wait for it again. A
      // second hello from the same page meets a bridge that boots once.
      frame.booted = false
      delete frame.el.dataset.cover
      boot(frame)
      return
    }
    if (message.kind === 'booted') {
      frame.booted = true
      frame.onSettled?.()
      const queued = frame.queue.splice(0)
      for (const item of queued) post(frame, { kind: 'event', type: item.type, detail: item.detail })
      return
    }
    if (message.kind === 'cover') {
      // The page asked for the whole screen (viewport-fit=cover): it runs
      // under the system bars and is told how much they cover.
      if (!isView(frame)) return
      frame.el.dataset.cover = ''
      tellLayout(frame)
      return
    }
    if (message.kind === 'drag') {
      if (!live.current.phone || !onScreen(frame)) return
      frame.dragging = message.phase === 'start' || message.phase === 'move'
      passDrag(frame.el, message)
      return
    }
    if (message.kind === 'log') {
      console.warn(`[plugin ${who}] ${String(message.text ?? '').slice(0, 500)}`)
      return
    }
    if (message.kind === 'failed') {
      // A view shows its own problem; a hidden page's would go unseen.
      const words = String(message.text ?? '').slice(0, 200)
      console.warn(`[plugin ${who}] ${words}`)
      if (frame.place.kind === 'background') live.current.toast(who, `It could not start: ${words}`)
      frame.onSettled?.()
      return
    }
    if (message.kind === 'key') {
      // The app's keys keep working from a focused plugin view: the ones
      // that move around the app, and only while the view has the focus.
      const combo = comboFromEvent(
        {
          key: String(message.key ?? ''),
          code: String(message.code ?? ''),
          ctrlKey: Boolean(message.ctrlKey),
          metaKey: Boolean(message.metaKey),
          altKey: Boolean(message.altKey),
          shiftKey: Boolean(message.shiftKey),
        },
        isMac,
      )
      const actionId = combo ? actionForCombo(live.current.bindings, combo) : null
      const action = CATALOG.find((a) => a.id === actionId)
      const focusedHere = typeof document !== 'undefined' && document.activeElement === frame.el
      if (!keyPassesUp(action, { view: frame.place.kind === 'view', focused: focusedHere })) return
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: String(message.key ?? '').slice(0, 32),
          code: String(message.code ?? '').slice(0, 32),
          ctrlKey: Boolean(message.ctrlKey),
          metaKey: Boolean(message.metaKey),
          altKey: Boolean(message.altKey),
          shiftKey: Boolean(message.shiftKey),
          repeat: Boolean(message.repeat),
          bubbles: true,
          cancelable: true,
        }),
      )
      return
    }
    // A call: answered only as the record allows, and with its own result.
    const reply = await answerCall(record, message, callsRef.current, frame)
    const { transfer, ...payload } = reply
    post(frame, { kind: 'reply', id: message.id, ...payload }, transfer)
  }

  useEffect(() => {
    const onMessage = (event) => onMessageRef.current?.(event)
    window.addEventListener('message', onMessage)
    return () => window.removeEventListener('message', onMessage)
  }, [])

  // The bars and the keyboard are written on the page's root, by the phone
  // shell or the web console; a frame hears when what covers it changed.
  useEffect(() => {
    const tell = () => { for (const frame of framesRef.current.values()) tellLayout(frame) }
    tell()
    if (!phone) return undefined
    const observer = new MutationObserver(tell)
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['style'] })
    window.addEventListener('resize', tell)
    return () => {
      observer.disconnect()
      window.removeEventListener('resize', tell)
    }
    // tellLayout reads refs only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [phone])

  // The app's reduce-motion switch reaches every frame as it changes.
  useEffect(() => {
    const observer = new MutationObserver(() => {
      const reduce = reduceMotionNow()
      for (const frame of framesRef.current.values()) postEvent(frame, 'motion', { reduce })
    })
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-reduce-motion'] })
    return () => observer.disconnect()
    // postEvent reads refs only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // Match the console without remounting a plugin or losing its view state.
  useEffect(() => {
    const root = document.documentElement
    const observer = new MutationObserver(() => {
      const detail = { theme: themeTokens(), colorScheme: root.dataset.theme }
      for (const frame of framesRef.current.values()) postEvent(frame, 'theme', detail)
    })
    observer.observe(root, { attributes: true, attributeFilter: ['data-theme'] })
    return () => observer.disconnect()
    // postEvent reads refs only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // ---- what the composers, the sidebar, the panes and Settings use ----

  const registerComposer = useCallback((handle, entry) => {
    const composers = grantsRef.current.composers
    composers.set(handle, entry)
    return () => {
      // Unmounted, or now another chat's composer: its grants end with it.
      if (composers.get(handle) === entry) composers.delete(handle)
      forgetComposer(grantsRef.current, handle)
    }
  }, [])

  // The user's click on a plugin's button: the one thing that lets the
  // plugin write in that composer.
  const clickInput = useCallback((pluginId, inputId, handle) => {
    grantClick(grantsRef.current, pluginId, handle, inputId)
    const entry = inputPage(live.current.records.get(pluginId)?.ui, inputId)
    const bgKey = backgroundKey(pluginId, entry)
    const pressed = document.activeElement?.closest?.('.plg-input')
    if (pressed) buttonRef.current.set(pluginId, pressed)
    clicksRef.current.push({ pluginId, entry, detail: { input: inputId, composer: handle } })
    setAwake((current) => (current.has(bgKey) ? current : new Set([...current, bgKey])))
    deliverClicks()
    // deliverClicks reads refs only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // A button's state in one composer: the plugin's, when it set it for
  // every composer or for this one; at rest otherwise.
  const inputState = useCallback(
    (pluginId, inputId, handle) => {
      const state = inputStates[`${pluginId}/${inputId}`]
      const mine = state && (!state.composer || state.composer === handle)
      return mine ? state : { state: 'idle', label: null, title: null }
    },
    [inputStates],
  )

  // The views and buttons for chats of one project (null: none): a Global
  // or Machine plugin's everywhere, a project's plugin's only there.
  const viewsFor = useCallback((projectId) => views.filter((v) => ridesProject(v.plugin, projectId)), [views])
  const inputsFor = useCallback((projectId) => inputs.filter((i) => ridesProject(i.plugin, projectId)), [inputs])

  const setNavigation = useCallback((nav) => {
    navRef.current = nav
  }, [])


  const viewInfo = useCallback(
    (key) => {
      const parsed = parseViewKey(key)
      if (!parsed) return null
      const record = records.get(parsed.pluginId) ?? null
      const view = record?.ui.views.find((v) => v.id === parsed.viewId) ?? null
      return { ...parsed, record, view, plugin: installed?.find((p) => p.id === parsed.pluginId) ?? null }
    },
    [records, installed],
  )

  // Settings saved from the form reach the plugin's frames too - values
  // and whether each secret is set, never a secret itself.
  const saveSettings = useCallback(
    async (pluginId, values) => {
      const view = settingsView(await api.savePluginSettings(pluginId, values))
      const read = withDefaults(view, live.current.records.get(pluginId)?.ui.settings ?? [])
      for (const frame of framesRef.current.values()) {
        if (frame.pluginId === pluginId) postEvent(frame, 'settings.changed', read)
      }
      return view
    },
    // postEvent reads refs only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api],
  )

  const loadSettings = useCallback(async (pluginId) => settingsView(await api.pluginSettings(pluginId)), [api])

  const value = useMemo(
    () => ({
      frameSrc,
      records,
      views,
      inputs,
      viewsFor,
      inputsFor,
      settingsPlugins,
      builtIns,
      registerFrame,
      registerComposer,
      clickInput,
      inputState,
      setNavigation,
      openSettings,
      viewInfo,
      noteOpened,
      openedFor,
      loadSettings,
      saveSettings,
    }),
    [frameSrc, records, views, inputs, viewsFor, inputsFor, settingsPlugins, builtIns, registerFrame, registerComposer, clickInput, inputState, setNavigation, openSettings, viewInfo, noteOpened, openedFor, loadSettings, saveSettings],
  )

  return (
    <PluginContext.Provider value={value}>
      {children}
      {/* Hidden frames: the pages of plugins that add composer buttons, up
          from their first click. */}
      <div className="plg-hidden" aria-hidden="true">
        {backgroundFrames.map(({ key, pluginId, entry, record }) => (
          <PluginFrame
            // An update reloads it, but not while its button is at work (a
            // recording, say).
            key={`${key}|${heldVersion(heldRef.current, key, record?.plugin.updated_at ?? '', inputBusy(inputStates, pluginId))}`}
            pluginId={pluginId}
            place={{ ...BACKGROUND, entry }}
            title={`${record?.name ?? pluginId} (background)`}
          />
        ))}
      </div>
      {sheet && (
        <ContextMenu
          {...sheet.place}
          anchorSide="above"
          label={sheet.title}
          items={[
            { header: sheet.title },
            ...sheet.items.map(({ id, icon, checked, ...item }) => ({
              ...item,
              icon: icon ? <PluginGlyph name={icon} size={16} /> : undefined,
              checked: checked ?? undefined,
              onSelect: () => answerSheet(sheet, id),
            })),
          ]}
          // A choice closes the menu first and names itself after, in the
          // same breath; only a menu closed without one answers null.
          onClose={() => {
            setSheet(null)
            queueMicrotask(() => answerSheet(sheet, null))
          }}
        />
      )}
      {!outer && <BuiltInBackgrounds />}
      {!outer && <Toasts />}
    </PluginContext.Provider>
  )
}

export function usePlugins() {
  return useContext(PluginContext)
}

// One plugin page in a frame: sandboxed to scripts alone (never the same
// origin), the microphone allowed only for a plugin given it.
export function PluginFrame({ pluginId, place, title, className = 'plg-frame', onSettled }) {
  const host = useContext(PluginContext)
  const record = host?.records.get(pluginId)
  if (!host || !record) return null
  return (
    <FrameElement
      host={host}
      pluginId={pluginId}
      kind={place.kind}
      view={place.view ?? null}
      entry={place.entry ?? null}
      allow={frameAllow(record.plugin.powers)}
      title={title}
      className={className}
      onSettled={onSettled}
    />
  )
}

// A view's page across updates of its plugin. The page on screen stays until
// the new version's has drawn behind it and the user is not in the old one,
// so nothing goes blank and nothing is taken from under their hands.
export function LivePluginFrame({ version, pluginId, place, title }) {
  const [shown, setShown] = useState(version)
  const [drawn, setDrawn] = useState(null)
  const box = useRef(null)
  const next = version === shown ? null : version

  useEffect(() => {
    if (next === null) return undefined
    const timer = setTimeout(() => setDrawn(next), SETTLE_MS)
    return () => clearTimeout(timer)
  }, [next])

  useEffect(() => {
    if (next === null || drawn !== next) return undefined
    const swap = () => {
      const old = box.current?.querySelector('iframe')
      if (document.activeElement === old) return
      setShown(next)
    }
    swap()
    const timer = setInterval(swap, IN_USE_MS)
    return () => clearInterval(timer)
  }, [next, drawn])

  // In this order and by version: a frame that moves in the page reloads.
  return (
    <div className="plg-view" ref={box}>
      {(next === null ? [shown] : [shown, next]).map((v) => (
        <PluginFrame
          key={v}
          pluginId={pluginId}
          place={place}
          title={title}
          className={v === shown ? 'plg-view-frame' : 'plg-view-frame plg-view-frame--next'}
          onSettled={() => setDrawn(v)}
        />
      ))}
    </div>
  )
}

// The frame itself, noted with the host before its page can speak: a
// layout effect runs before the browser gets a turn to load the frame.
function FrameElement({ host, pluginId, kind, view, entry, allow, title, className, onSettled }) {
  const ref = useRef(null)
  const { registerFrame } = host
  const settled = useRef(onSettled)
  settled.current = onSettled
  useLayoutEffect(() => {
    if (!ref.current) return undefined
    return registerFrame(ref.current, { pluginId, place: { kind, view, entry }, onSettled: () => settled.current?.() })
  }, [registerFrame, pluginId, kind, view, entry])
  return (
    <iframe
      ref={ref}
      className={className}
      title={title}
      src={host.frameSrc}
      sandbox={FRAME_SANDBOX}
      allow={allow}
      referrerPolicy="no-referrer"
    />
  )
}
