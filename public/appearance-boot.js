// Synchronous and dependency-free so the startup screen uses the saved
// appearance even if the React bundle is slow or unavailable. It runs in the
// head, so what it sets is right on the first frame.
(() => {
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
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content', '#fbfcfe')
  }
  if (prefs.reduce_motion ?? saved('openremote-reduce-motion') === '1') root.setAttribute('data-reduce-motion', '')
  if (prefs.density === 'compact') root.setAttribute('data-density', 'compact')

  // What the startup screen (src/workspace-boot.html) is about to become.
  const params = new URLSearchParams(location.search)
  const phone = !web && (params.has('mobile') || ('__TAURI_INTERNALS__' in window && /Android|iPhone|iPad|iPod/i.test(navigator.userAgent)))
  root.dataset.boot = web ? 'web' : phone ? 'phone' : 'desktop'
  const cloud = web || saved('openremote-mode') === 'cloud'
  if (cloud) root.dataset.bootMode = 'cloud'
  // No workspace follows a chat's own window or the first run.
  if (!web && (params.get('window') === 'chat' || saved('openremote-onboarded') !== '1')) root.dataset.bootPane = 'none'
  else if (!['', 'new'].includes(location.hash.slice(1) || (web ? '' : saved('openremote-last-view') ?? ''))) root.dataset.bootPane = 'view'

  // The rows under New chat: the tools chosen, Machines in Cloud, and More.
  const chosen = Array.isArray(prefs.sidebar_tools) ? [...new Set(prefs.sidebar_tools)] : ['bots', 'board', 'automations', 'skills']
  let rows = chosen.filter((id) => id !== 'machines').length + 1
  // An older saved list gains Automations: see sidebarShortcuts.
  if (prefs.sidebar_tools?.length && !(prefs.sidebar_tools_version >= 2) && !chosen.includes('automations')) rows += 1
  if (cloud) rows += 1
  if (prefs.sidebar_search === 'inline') {
    rows += 1
    root.dataset.bootSearch = 'inline'
  }
  root.style.setProperty('--startup-tools', rows)

  // One clock for every loading placeholder, so they share one light and a
  // new one joins the pass that is already on its way.
  document.addEventListener('animationstart', (event) => {
    if (event.animationName !== 'skeleton-light') return
    for (const animation of event.target.getAnimations({ subtree: true })) {
      if (animation.animationName === 'skeleton-light') animation.startTime = 0
    }
  }, true)
})()
