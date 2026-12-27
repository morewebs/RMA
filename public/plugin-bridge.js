// The bridge inside every JavaScript plugin's frame. The console loads it
// first, before any of the plugin's own code, into a frame sandboxed to
// scripts alone: no same origin, so the frame can read nothing of the
// console, and a policy that lets it reach no address of its own.
//
// It gives the plugin `window.openremote` - calls carried to the console
// over postMessage, each numbered and answered - then asks the console for
// the plugin's page and builds it here: the markup and styles, pictures as
// data: URLs, and the scripts, in order, as blob: scripts made inside this
// frame (the only scripts the frame's policy runs besides this one).
//
// It never holds the daemon's token or address: every call it makes is
// answered by the console, which asks the daemon itself.
//
// docs/plugins/js-api.md is the plugin author's side of this file.
;(() => {
  'use strict'
  const host = window.parent
  if (!host || host === window) return

  const pending = new Map()
  const clickHandlers = new Set()
  const settingsHandlers = new Set()
  const layoutHandlers = new Set()
  const waitingClicks = []
  let next = 1
  let booted = false
  let info = null

  const send = (message, transfer) => host.postMessage({ openremote: 1, ...message }, '*', transfer ?? [])

  function call(method, params = {}, transfer) {
    return new Promise((resolve, reject) => {
      const id = next++
      pending.set(id, { resolve, reject })
      send({ kind: 'call', id, method, params }, transfer)
    })
  }

  function report(problem) {
    const text = String(problem?.message ?? problem)
    send({ kind: 'log', text })
  }

  function safely(handler, detail) {
    try {
      const result = handler(detail)
      if (result && typeof result.catch === 'function') result.catch(report)
    } catch (err) {
      report(err)
    }
  }

  // ---- files: the plugin's own, read through the console ----

  const local = (url) => typeof url === 'string' && url !== '' && !/^([a-z][a-z0-9+.-]*:|\/\/|#)/i.test(url)

  // A path the page names, against the folder of the page that names it.
  function resolve(from, path) {
    const folder = from.includes('/') ? from.slice(0, from.lastIndexOf('/') + 1) : ''
    const url = new URL(path, `https://plugin.invalid/${folder}`)
    return decodeURIComponent(url.pathname.slice(1))
  }

  function base64(bytes) {
    const view = new Uint8Array(bytes)
    let binary = ''
    for (let i = 0; i < view.length; i += 0x8000) binary += String.fromCharCode.apply(null, view.subarray(i, i + 0x8000))
    return btoa(binary)
  }

  const readFile = (path) => call('files.read', { path })

  async function readText(path) {
    const { bytes } = await readFile(path)
    return new TextDecoder().decode(bytes)
  }

  async function readDataUrl(path) {
    const { bytes, type } = await readFile(path)
    return `data:${(type || 'application/octet-stream').split(';')[0]};base64,${base64(bytes)}`
  }

  // ---- the page ----

  const baseStyle = document.createElement('style')
  baseStyle.setAttribute('data-openremote', 'base')

  // Where the page stands; the console says (src/plugin-layout.js).
  let layout = frozenLayout({ phone: false, safeArea: {}, keyboard: 0, textSize: 13 })
  let look = { vars: '', scheme: 'dark' }

  function frozenLayout({ phone, safeArea, keyboard, textSize }) {
    const size = (value) => (Number.isFinite(value) && value > 0 ? value : 0)
    const { top, right, bottom, left } = safeArea ?? {}
    return Object.freeze({
      phone: phone === true,
      safeArea: Object.freeze({ top: size(top), right: size(right), bottom: size(bottom), left: size(left) }),
      keyboard: size(keyboard),
      textSize: size(textSize) || 13,
    })
  }

  function applyTheme(tokens, colorScheme) {
    const vars = Object.entries(tokens ?? {})
      .filter(([name, value]) => /^--[a-z0-9-]+$/.test(name) && typeof value === 'string' && !/[;{}<]/.test(value))
      .map(([name, value]) => `${name}: ${value};`)
      .join(' ')
    look = { vars, scheme: colorScheme === 'light' ? 'light' : 'dark' }
    drawBase()
  }

  function drawBase() {
    const { safeArea, keyboard, textSize } = layout
    const room = Object.entries(safeArea).map(([side, value]) => `--safe-${side}: ${value}px;`).join(' ')
    baseStyle.textContent =
      `:root { color-scheme: ${look.scheme}; ${look.vars} ${room} --keyboard-height: ${keyboard}px; --text-size: ${textSize}px; } ` +
      'html, body { margin: 0; min-height: 100%; background: var(--bg-app); color: var(--text-1); ' +
      'font: var(--text-size)/1.5 var(--font-sans, system-ui, sans-serif); } ' +
      '*, *::before, *::after { box-sizing: border-box; } ' +
      // Nothing here outranks a rule of the page's own.
      ':where(html[data-phone]) { -webkit-tap-highlight-color: transparent; -webkit-text-size-adjust: 100%; } ' +
      ':where(html[data-phone]) :where(input, select, textarea) { font-size: 16px; }'
    if (!baseStyle.isConnected) document.head.prepend(baseStyle)
  }

  function applyLayout(next) {
    if (!next) return
    layout = frozenLayout(next)
    document.documentElement.toggleAttribute('data-phone', layout.phone)
    drawBase()
    keepFieldInSight()
  }

  // The field being typed in stays above the keyboard.
  function keepFieldInSight() {
    const field = document.activeElement
    if (!layout.phone || !field?.matches('input, textarea, select, [contenteditable=""], [contenteditable="true"]')) return
    const { top, bottom } = field.getBoundingClientRect()
    if (top < 0 || bottom > window.innerHeight - layout.keyboard) field.scrollIntoView({ block: 'center' })
  }

  window.addEventListener('resize', keepFieldInSight)

  // A page that draws behind the system bars says so as any web page does.
  let covering = false
  function askForEdges() {
    if (covering || !/\bviewport-fit\s*=\s*cover\b/i.test(document.querySelector('meta[name="viewport"]')?.content ?? '')) return
    covering = true
    send({ kind: 'cover' })
  }

  function applyMotion(reduce) {
    if (reduce) document.documentElement.setAttribute('data-reduce-motion', '')
    else document.documentElement.removeAttribute('data-reduce-motion')
  }

  // A page that could not be built: said in the frame (a view shows it)
  // and to the console (which tells the user when no view would).
  function showProblem(words) {
    send({ kind: 'failed', text: String(words) })
    const note = document.createElement('p')
    note.textContent = words
    note.style.cssText = 'margin: 32px; color: var(--text-3); font-size: 13px;'
    document.body.replaceChildren(note)
  }

  // One of the plugin's scripts, run as a blob: script made here. The
  // sourceURL names the file in the developer tools.
  function runScript(code, label, module) {
    return new Promise((done) => {
      const name = String(label).replace(/[\r\n]/g, ' ')
      const url = URL.createObjectURL(new Blob([`${code}\n//# sourceURL=${name}`], { type: 'text/javascript' }))
      const script = document.createElement('script')
      if (module) script.type = 'module'
      script.async = false
      script.src = url
      script.onload = () => {
        URL.revokeObjectURL(url)
        done()
      }
      script.onerror = () => {
        URL.revokeObjectURL(url)
        report(`${name} did not run`)
        done()
      }
      document.body.append(script)
    })
  }

  // An HTML page: its scripts set aside, its linked stylesheets and
  // pictures read in, its markup in place - then the scripts, in order.
  async function buildPage(html, path) {
    const page = new DOMParser().parseFromString(html, 'text/html')
    const scripts = []
    for (const script of page.querySelectorAll('script')) {
      scripts.push({ src: script.getAttribute('src'), type: (script.getAttribute('type') ?? '').trim(), code: script.textContent ?? '' })
      script.remove()
    }
    for (const link of page.querySelectorAll('link[rel~="stylesheet"][href]')) {
      const href = link.getAttribute('href')
      const style = page.createElement('style')
      if (local(href)) {
        try {
          style.textContent = await readText(resolve(path, href))
        } catch (err) {
          report(err)
        }
      } else {
        report(`left out ${href}: a plugin's styles come from its own folder`)
      }
      link.replaceWith(style)
    }
    for (const element of page.querySelectorAll('[src], video[poster]')) {
      for (const name of ['src', 'poster']) {
        const value = element.getAttribute(name)
        if (!value || !local(value)) continue
        try {
          element.setAttribute(name, await readDataUrl(resolve(path, value)))
        } catch (err) {
          report(err)
        }
      }
    }
    if (page.title) document.title = page.title
    for (const node of [...page.head.childNodes]) document.head.append(document.adoptNode(node))
    askForEdges()
    for (const attr of [...page.body.attributes]) document.body.setAttribute(attr.name, attr.value)
    for (const node of [...page.body.childNodes]) document.body.append(document.adoptNode(node))
    for (const script of scripts) {
      const module = /^module$/i.test(script.type)
      // A data block (JSON, a template) is not a script to run.
      if (script.type && !module && !/^(text|application)\/(java|ecma)script$/i.test(script.type)) continue
      if (script.src && !local(script.src)) {
        report(`left out ${script.src}: a plugin's scripts come from its own folder`)
        continue
      }
      try {
        const file = script.src ? resolve(path, script.src) : path
        const code = script.src ? await readText(file) : script.code
        await runScript(code, file, module)
      } catch (err) {
        report(err)
      }
    }
  }

  async function boot(message) {
    info = { plugin: message.plugin, place: message.place }
    applyTheme(message.theme, message.colorScheme)
    applyMotion(message.reduceMotion)
    applyLayout(message.layout)
    const entry = message.entry?.path
    if (!entry) {
      showProblem(message.error ?? 'This plugin has no page.')
      return
    }
    let text
    try {
      text = await readText(entry)
    } catch (err) {
      showProblem(err?.message ?? String(err))
      return
    }
    if (/\.html?$/i.test(entry)) await buildPage(text, entry)
    else await runScript(text, entry, /\.mjs$/i.test(entry))
    askForEdges()
    // A plugin written for a page that loads the usual way waits for
    // these; here its scripts run after the page is in place.
    document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }))
    window.dispatchEvent(new Event('load'))
    send({ kind: 'booted' })
  }

  function deliver(message) {
    if (message.type === 'composer.click') {
      if (!clickHandlers.size) {
        waitingClicks.push(message.detail)
        return
      }
      for (const handler of clickHandlers) safely(handler, message.detail)
    } else if (message.type === 'settings.changed') {
      for (const handler of settingsHandlers) safely(handler, message.detail)
    } else if (message.type === 'theme') {
      applyTheme(message.detail?.theme, message.detail?.colorScheme)
    } else if (message.type === 'motion') {
      applyMotion(message.detail?.reduce)
    } else if (message.type === 'layout') {
      applyLayout(message.detail)
      for (const handler of layoutHandlers) safely(handler, layout)
    }
  }

  // ---- fetch, through the console and the daemon ----

  const NULL_BODY = new Set([101, 103, 204, 205, 304])

  async function pluginFetch(input, init = {}) {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input?.url
    if (!url) throw new TypeError('openremote.fetch needs an address')
    const method = String(init.method ?? 'GET').toUpperCase()
    const headers = new Headers(init.headers ?? {})
    let body = null
    if (init.body != null) {
      if (typeof ReadableStream !== 'undefined' && init.body instanceof ReadableStream) {
        throw new TypeError('openremote.fetch takes a body of text, bytes, a Blob or FormData, not a stream')
      }
      // A Request works out the bytes and, for FormData, the multipart
      // type with its boundary - the same body fetch itself would send.
      const shaped = new Request('https://plugin.invalid/', { method: 'POST', body: init.body, headers })
      body = await shaped.arrayBuffer()
      const type = shaped.headers.get('content-type')
      if (type && !headers.has('content-type')) headers.set('content-type', type)
    }
    const signal = init.signal
    if (signal?.aborted) throw new DOMException('The request was stopped', 'AbortError')
    const asked = call('fetch', { url: String(url), method, headers: [...headers], body, timeoutMs: init.timeoutMs ?? null }, body ? [body] : [])
    const reply = await (signal
      ? Promise.race([
          asked,
          new Promise((_, reject) => signal.addEventListener('abort', () => reject(new DOMException('The request was stopped', 'AbortError')), { once: true })),
        ])
      : asked)
    // A Response takes 200-599; anything else from a server is a broken
    // answer, and reads as one.
    const status = reply.status >= 200 && reply.status <= 599 ? reply.status : 502
    return new Response(NULL_BODY.has(status) || method === 'HEAD' ? null : reply.body, {
      status,
      headers: reply.headers,
    })
  }

  // ---- the plugin's API ----

  const api = {
    version: 1,
    get plugin() {
      return info?.plugin ?? null
    },
    // 'background' (a hidden frame, for composer buttons) or 'view'.
    get place() {
      return info?.place?.kind ?? null
    },
    get view() {
      return info?.place?.view ?? null
    },
    // { phone, safeArea, keyboard, textSize }: what the page has to fit.
    get layout() {
      return layout
    },
    onLayout(handler) {
      layoutHandlers.add(handler)
      return () => layoutHandlers.delete(handler)
    },
    haptic: (kind = 'tick') => call('haptic', { kind }),
    // A list of choices: a sheet on a phone, a menu at the press elsewhere.
    sheet: ({ title, items } = {}) =>
      call('sheet', {
        title: title ?? null,
        items: [...(items ?? [])].map((item) => {
          const { id, label, hint, icon, checked, danger, disabled } = item ?? {}
          return { id, label, hint, icon, checked, danger, disabled }
        }),
        at: pressed(),
      }),
    composer: {
      insert: (text, options = {}) => call('composer.insert', { text: String(text ?? ''), composer: options.composer ?? null }),
      async attach(file, options = {}) {
        const blob = file instanceof Blob ? file : new Blob([file], { type: options.type ?? '' })
        const bytes = await blob.arrayBuffer()
        return call(
          'composer.attach',
          { name: options.name ?? file?.name ?? 'attachment', mime: blob.type || options.type || '', bytes, composer: options.composer ?? null },
          [bytes],
        )
      },
      setState: (input, state = {}, options = {}) =>
        call('composer.setState', {
          input,
          state: state.state ?? 'idle',
          label: state.label ?? null,
          title: state.title ?? null,
          composer: options.composer ?? null,
        }),
      onClick(handler) {
        clickHandlers.add(handler)
        while (waitingClicks.length) {
          const detail = waitingClicks.shift()
          for (const each of clickHandlers) safely(each, detail)
        }
        return () => clickHandlers.delete(handler)
      },
    },
    chats: {
      list: () => call('chats.list'),
      read: (id) => call('chats.read', { id }),
      start: (options = {}) =>
        call('chats.start', {
          text: options.text ?? '',
          harness: options.harness ?? null,
          workspace: options.workspace ?? null,
          model: options.model ?? null,
        }),
      steer: (id, text) => call('chats.steer', { id, text: String(text ?? '') }),
      stop: (id) => call('chats.stop', { id }),
    },
    fetch: pluginFetch,
    // The user's voice models. RMA picks the model and holds its key.
    models: {
      chosen: (kind) => call('models.chosen', { kind }),
      async transcribe({ audio, mime, language, prompt } = {}) {
        const blob = audio instanceof Blob ? audio : new Blob(audio ? [audio] : [])
        const bytes = await blob.arrayBuffer()
        return call(
          'models.transcribe',
          { audio: bytes, mime: mime ?? blob.type, language: language ?? null, prompt: prompt ?? null },
          [bytes],
        )
      },
      async speak({ text, voice } = {}) {
        const reply = await call('models.speak', { text: String(text ?? ''), voice: voice ?? null })
        return { audio: new Blob([reply.audio], { type: reply.mime }), mime: reply.mime, model: reply.model }
      },
    },
    // A process plugin's page asking its own program (its ui/request).
    program: {
      request: (name, params = {}) => call('program.request', { name: String(name ?? ''), params: params ?? {} }),
    },
    settings: {
      get: () => call('settings.get'),
      onChange(handler) {
        settingsHandlers.add(handler)
        return () => settingsHandlers.delete(handler)
      },
    },
    ui: {
      toast: (text) => call('ui.toast', { text: String(text ?? '') }),
      openView: (view) => call('ui.openView', { view: view ?? null }),
      openSettings: () => call('ui.openSettings'),
      connectModels: (kind) => call('ui.connectModels', { kind }),
    },
    files: {
      async read(path, options = {}) {
        const { bytes, type } = await readFile(path)
        const as = options.as ?? 'text'
        if (as === 'arraybuffer') return bytes
        if (as === 'blob') return new Blob([bytes], { type })
        if (as === 'dataurl') return `data:${(type || 'application/octet-stream').split(';')[0]};base64,${base64(bytes)}`
        return new TextDecoder().decode(bytes)
      },
    },
  }

  Object.defineProperty(window, 'openremote', { value: Object.freeze(api), writable: false, configurable: false })

  window.addEventListener('message', (event) => {
    if (event.source !== host) return
    const message = event.data
    if (!message || message.openremote !== 1) return
    if (message.kind === 'reply') {
      const waiting = pending.get(message.id)
      if (!waiting) return
      pending.delete(message.id)
      if (message.error != null) {
        const refused = new Error(message.error)
        if (typeof message.code === 'string') refused.code = message.code
        waiting.reject(refused)
      }
      else waiting.resolve(message.result)
    } else if (message.kind === 'boot' && !booted) {
      booted = true
      boot(message).catch((err) => {
        report(err)
        showProblem(`This plugin's page did not load: ${err?.message ?? err}`)
      })
    } else if (message.kind === 'event') {
      deliver(message)
    }
  })

  // Where a menu belongs: at the last press, or under the control in focus
  // when the keyboard asked for it.
  let press = null
  window.addEventListener('pointerdown', (event) => { press = { x: event.clientX, y: event.clientY } }, { capture: true, passive: true })
  window.addEventListener('keydown', () => { press = null }, { capture: true, passive: true })
  function pressed() {
    if (press) return press
    const box = document.activeElement === document.body ? null : document.activeElement?.getBoundingClientRect()
    return box ? { x: box.left, y: box.bottom } : null
  }

  // ---- a sideways drag the page has no use for ----
  // The frame keeps every touch on it, so the app's drawer would never open
  // from here. A drag nothing in the page answers is told to the console.
  // Screen positions: the frame itself moves with the finger.

  const OWN_DRAG = 'input[type="range"], [role="slider"], [role="listbox"], [role="menu"], [data-swipe-ignore]'
  let swipe = null

  function pageUses(target, dx) {
    if (!(target instanceof Element)) return false
    if (target.closest(OWN_DRAG)) return true
    for (let el = target; el; el = el.parentElement) {
      const style = getComputedStyle(el)
      // A page that takes sideways touches itself says so with touch-action.
      if (!/auto|manipulation|pan-x|pan-left|pan-right/.test(style.touchAction || 'auto')) return true
      if (el.scrollWidth <= el.clientWidth + 1) continue
      const root = el === document.documentElement || el === document.body
      if (root ? /hidden|clip/.test(style.overflowX) : !/auto|scroll/.test(style.overflowX)) continue
      if (dx < 0 ? el.scrollLeft + el.clientWidth < el.scrollWidth - 1 : el.scrollLeft > 1) return true
    }
    return false
  }

  const tell = (phase, x, y, at) => send({ kind: 'drag', phase, x, y, at })
  const fingerOf = (event) => [...event.changedTouches].find((touch) => touch.identifier === swipe?.id)

  window.addEventListener(
    'touchstart',
    (event) => {
      if (swipe?.claimed) tell('cancel', swipe.x, swipe.y, event.timeStamp)
      swipe = null
      if (!layout.phone || info?.place?.kind !== 'view' || event.touches.length !== 1 || event.defaultPrevented) return
      const touch = event.changedTouches[0]
      swipe = { id: touch.identifier, x: touch.screenX, y: touch.screenY, at: event.timeStamp, target: event.target, claimed: false }
    },
    { passive: true },
  )
  window.addEventListener(
    'touchmove',
    (event) => {
      const touch = swipe && fingerOf(event)
      if (!touch) return
      if (!swipe.claimed) {
        const dx = touch.screenX - swipe.x
        const dy = touch.screenY - swipe.y
        if (event.defaultPrevented || !event.cancelable) {
          swipe = null
          return
        }
        if (Math.max(Math.abs(dx), Math.abs(dy)) < 8) return
        if (Math.abs(dx) <= Math.abs(dy) * 1.2 || pageUses(swipe.target, dx) || String(window.getSelection() ?? '')) {
          swipe = null
          return
        }
        swipe.claimed = true
        tell('start', swipe.x, swipe.y, swipe.at)
      }
      if (event.cancelable) event.preventDefault()
      tell('move', touch.screenX, touch.screenY, event.timeStamp)
    },
    { passive: false },
  )
  for (const [type, phase] of [['touchend', 'end'], ['touchcancel', 'cancel']]) {
    window.addEventListener(
      type,
      (event) => {
        const touch = swipe && fingerOf(event)
        if (!touch) return
        if (swipe.claimed) tell(phase, touch.screenX, touch.screenY, event.timeStamp)
        swipe = null
      },
      { passive: true },
    )
  }

  window.addEventListener('error', (event) => report(event.message || 'a script failed'))
  window.addEventListener('unhandledrejection', (event) => report(event.reason ?? 'a promise failed'))

  // The app's keys keep working while a plugin's view has focus: a key
  // with Ctrl, Cmd or Alt goes up to the console - unless the plugin took
  // it, or the user is typing in one of the page's own fields (AltGr
  // characters ride Ctrl+Alt on Windows).
  window.addEventListener('keydown', (event) => {
    if (event.defaultPrevented || !(event.ctrlKey || event.metaKey || event.altKey)) return
    if (['Control', 'Meta', 'Alt', 'Shift', 'AltGraph'].includes(event.key)) return
    if (event.getModifierState?.('AltGraph')) return
    const target = event.target
    if (target instanceof Element && target.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"]')) return
    send({
      kind: 'key',
      key: event.key,
      code: event.code,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      altKey: event.altKey,
      shiftKey: event.shiftKey,
      repeat: event.repeat,
    })
  })

  // Say hello until the console answers: the frame can be up a moment
  // before the console has noted it.
  let tries = 0
  const knock = setInterval(() => {
    if (booted || ++tries > 25) clearInterval(knock)
    else send({ kind: 'ready' })
  }, 400)
  send({ kind: 'ready' })
})()
