// Synchronous and dependency-free so the startup screen uses the saved
// appearance even if the React bundle is slow or unavailable. It runs in the
// head, so what it sets is right on the first frame.
(() => {
  const PAGES = ['board', 'bots', 'skills', 'issues', 'plugins', 'automations', 'machines', 'account', 'teams', 'feed', 'memory', 'artifacts', 'files', 'terminal']
  const root = document.documentElement
  const web = document.currentScript?.dataset.app === 'web'
  const saved = (key) => {
    try { return localStorage.getItem(key) } catch { return null }
  }
  let prefs = {}
  try {
    prefs = JSON.parse(saved('openremote-prefs')) ?? {}
  } catch { /* Unreadable preferences leave the defaults. */ }

  const light = prefs.appearance === 'light' ||
    (prefs.appearance === 'system' && matchMedia('(prefers-color-scheme: light)').matches)
  if (light) {
    root.setAttribute('data-theme', 'light')
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content', '#f7f8fa')
  }
  if (prefs.reduce_motion ?? saved('openremote-reduce-motion') === '1') root.setAttribute('data-reduce-motion', '')
  if (prefs.density === 'compact') root.setAttribute('data-density', 'compact')

  // What the startup screen (src/workspace-boot.html) is about to become.
  const params = new URLSearchParams(location.search)
  const phone = !web && (params.has('mobile') || ('__TAURI_INTERNALS__' in window && /Android|iPhone|iPad|iPod/i.test(navigator.userAgent)))
  root.dataset.boot = web ? 'web' : phone ? 'phone' : 'desktop'
  // A phone has no computer of its own to be local to.
  const cloud = web || phone || saved('openremote-mode') === 'cloud'
  if (cloud) root.dataset.bootMode = 'cloud'
  // No workspace follows a chat's own window or the first run.
  if (!web && (params.get('window') === 'chat' || saved('openremote-onboarded') !== '1')) root.dataset.bootPane = 'none'
  const parse = (text) => {
    try { return JSON.parse(text) } catch { return null }
  }
  // The view that opens: these three open over New chat, any other name is a
  // page, and what is left is a chat.
  const view = location.hash.slice(1) || (web ? '' : saved('openremote-last-view')) || 'new'
  if (!root.dataset.bootPane && !['new', 'settings', 'metrics', 'mobile'].includes(view)) {
    root.dataset.bootPane = /^bots(\/|$)/.test(view) ? 'bots' : /[:/]/.test(view) || PAGES.includes(view) ? 'page' : 'chat'
  }

  // Bots opens on a conversation, on its list, or on a page of its own, with a
  // row for each bot it had (src/bot-names.js). Counted, never named.
  let bots = null
  if (root.dataset.bootPane === 'bots') {
    const names = parse(saved('openremote-bot-names')) ?? {}
    const machines = Object.values(names)
    const known = (names.local ?? (machines.length === 1 ? machines[0] : null))?.bots
    const count = known ? Object.values(known).filter((bot) => bot && !bot.deleted).length : null
    const at = view.split('/')[1] ?? ''
    root.dataset.bootBots = at.startsWith('+') || count === 0 ? 'page' : at ? 'talk' : count ? 'land' : 'list'
    if (count >= 6) root.dataset.bootBotSearch = ''
    // As many as the list itself shows while it does not know.
    bots = Math.min(5, count ?? 3)
  }

  // Where that new chat starts. In this order: its draft's choices, the place a
  // reload left it in, the starred setup's project (openingChoices in
  // src/new-chat-opening.js). No project is the home folder.
  const kept = (key) => {
    try { return sessionStorage.getItem(key) } catch { return null }
  }
  const starts = parse(saved('openremote-new-chat-start'))
  const setups = parse(saved('openremote-presets'))
  const draft = kept('openremote-draft:new') ? parse(kept('openremote-draft:new#choices')) : null
  const left = draft ?? parse(kept('openremote-new-chat-places'))?.new
  // A project of another computer is out of reach in Local.
  const here = left && (cloud || !left.target) ? left : null
  const project = here?.projectId
    ?? (starts?.mode === 'same' && Array.isArray(setups) && !here?.workspace ? setups.find((setup) => setup?.id === starts.setupId)?.projectId : null)
  if (project || here?.workspace) {
    const last = parse(saved('openremote-new-chat-project'))
    const named = project && last?.id === project && typeof last.name === 'string' && last.name && prefs.privacy_mode !== true
    root.dataset.bootPlace = named ? 'named' : 'unknown'
    if (named) root.style.setProperty('--boot-place', JSON.stringify(last.name))
  }

  // The rows under New chat: the tools chosen, in their order, then More.
  // The rules are sidebarShortcuts, moreTools and withLoneTool (src/sidebar-tools.js).
  const moved = (id) => (id === 'feed' ? 'board' : id)
  const list = Array.isArray(prefs.sidebar_tools) ? [...new Set(prefs.sidebar_tools.map(moved))] : ['bots', 'board', 'automations', 'skills', 'machines']
  if (prefs.sidebar_tools?.length && !(prefs.sidebar_tools_version >= 2) && !list.includes('automations')) {
    list.splice(list.includes('board') ? list.indexOf('board') + 1 : list.length, 0, 'automations')
  }
  const browser = '__TAURI_INTERNALS__' in window
  const rows = [
    ...list.filter((id) => id === 'bots'),
    ...list.filter((id) => id !== 'bots' && id !== 'machines' && (id !== 'browser' || browser)),
  ]
  // Machines stands where it was put, and only in Cloud.
  if (cloud) {
    const scrolling = list.filter((id) => id !== 'bots' && (id !== 'browser' || browser))
    const at = scrolling.indexOf('machines')
    if (at >= 0) rows.splice(rows.length - (scrolling.length - 1 - at), 0, 'machines')
  }
  // A single place left over has More's spot to itself (withLoneTool).
  const spare = ['bots', 'board', 'issues', 'files', 'terminal', 'skills', ...(browser ? ['browser'] : [])].filter((id) => !list.includes(id))
  if (spare.length === 1) rows.push(spare[0])
  if (spare.length < 2) root.dataset.bootMore = 'none'
  if (prefs.sidebar_search === 'inline') root.dataset.bootSearch = 'inline'
  // The open page's own row, or More when it has none.
  const place = { plugins: 'skills', feed: 'board' }[view] ?? view
  const open = rows.includes(place) ? `[data-tool="${place}"]` : ['board', 'issues', 'files', 'terminal', 'skills'].includes(place) ? '.startup-more' : null
  root.dataset.bootTools = rows.join(' ')
  try {
    const sheet = new CSSStyleSheet()
    sheet.replaceSync(rows.map((id, order) => `.startup-tools > [data-tool="${CSS.escape(id)}"] { display: flex; order: ${order + 1}; }`).join('')
      + (open ? `.startup-tools > ${open} { background: var(--surface-selected); } .startup-tools > ${open} > svg { color: var(--text-accent); }` : '')
      + (bots === null ? '' : `.startup-bot-row:nth-child(n + ${bots + 1}) { display: none; }`))
    document.adoptedStyleSheets = [sheet]
  } catch { /* An old browser starts without the tools. */ }

  // One clock for every loading placeholder, so they share one light and a
  // new one joins the pass that is already on its way.
  document.addEventListener('animationstart', (event) => {
    if (event.animationName !== 'skeleton-light') return
    for (const animation of event.target.getAnimations({ subtree: true })) {
      if (animation.animationName === 'skeleton-light') animation.startTime = 0
    }
  }, true)
})()
