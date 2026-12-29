// The screen of a terminal: xterm.js, in the app's type and colours. It draws
// what it is given and says what was typed; the machine is link.js's.

import { Terminal } from '@xterm/xterm'
import { Unicode11Addon } from '@xterm/addon-unicode11'
import { WebLinksAddon } from '@xterm/addon-web-links'
import { WebglAddon } from '@xterm/addon-webgl'
import '@xterm/xterm/css/xterm.css'
import '@fontsource/geist-mono/600.css'
import { coloursOf } from './colours.js'

const FACE = 'Geist Mono'
const FONT = `"${FACE}", "Cascadia Mono", Consolas, Menlo, monospace`
const encoder = new TextEncoder()
export const bytesOf = (text) => encoder.encode(text)
const MAC = /mac/i.test(navigator.platform)

function appColours(host) {
  const probe = host.ownerDocument.createElement('span')
  host.append(probe)
  const read = (name) => {
    probe.style.color = `var(${name})`
    return getComputedStyle(probe).color
  }
  const colours = coloursOf(document.documentElement.dataset.theme === 'light', read)
  probe.remove()
  return colours
}

/** The letters are measured, so their font has to be there first. */
export const fontReady = (size) => Promise.all([400, 600].map((weight) => document.fonts.load(`${weight} ${size}px "${FACE}"`))).catch(() => {})

/**
 * `on` has `type(bytes)`, `link(url)`, `answers()`, `copied()` and `keeps(event)`,
 * which is true for a key that is the app's and not the shell's.
 */
export function createScreen(host, { fontSize, phone = false, on }) {
  const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.hasAttribute('data-reduce-motion')
  const term = new Terminal({
    allowProposedApi: true,
    cols: 80, rows: 24,
    fontFamily: FONT, fontSize, fontWeight: '400', fontWeightBold: '600', lineHeight: 1.25,
    scrollback: phone ? 4000 : 10_000,
    cursorBlink: false, cursorInactiveStyle: phone ? 'block' : 'outline',
    minimumContrastRatio: 4.5,
    smoothScrollDuration: 0,
    macOptionClickForcesSelection: true,
    overviewRuler: { width: 10 },
    theme: appColours(host),
    linkHandler: { activate: (_event, url) => on.link(url) },
  })
  term.loadAddon(new Unicode11Addon())
  term.unicode.activeVersion = '11'
  term.loadAddon(new WebLinksAddon((_event, url) => on.link(url)))
  term.open(host)
  let gl = null
  // Faster for a large screen. A phone's is small, and takes the picture away
  // from an app that was in the background.
  if (!phone) {
    try {
      gl = new WebglAddon()
      gl.onContextLoss(() => { gl?.dispose(); gl = null })
      term.loadAddon(gl)
    } catch { gl = null }
  }

  // A program asks its terminal things. Every screen that shows it would
  // answer, and again for each question in what it is only catching up on.
  const quiet = () => !on.answers()
  const asks = (data) => data.includes('?') && quiet()
  for (const id of [{ final: 'c' }, { prefix: '>', final: 'c' }, { prefix: '=', final: 'c' }, { final: 'n' }, { prefix: '?', final: 'n' }, { prefix: '>', final: 'q' }, { intermediates: '$', final: 'p' }, { prefix: '?', intermediates: '$', final: 'p' }]) term.parser.registerCsiHandler(id, quiet)
  term.parser.registerDcsHandler({ intermediates: '$', final: 'q' }, quiet)
  for (const id of [4, 10, 11, 12]) term.parser.registerOscHandler(id, asks)
  // Copied in a program over there, for the clipboard here. Never the other way.
  term.parser.registerOscHandler(52, (data) => {
    const text = data.slice(data.indexOf(';') + 1)
    if (quiet() || !text || text === '?') return true
    try { void navigator.clipboard.writeText(new TextDecoder().decode(Uint8Array.from(atob(text), (sign) => sign.charCodeAt(0)))).catch(() => {}) } catch { /* not base64 */ }
    return true
  })

  term.onData((text) => on.type(bytesOf(text)))
  term.onBinary((text) => on.type(Uint8Array.from(text, (sign) => sign.charCodeAt(0))))

  const copy = () => {
    const text = term.getSelection()
    if (!text) return false
    void navigator.clipboard.writeText(text).then(() => on.copied?.(), () => {})
    return true
  }
  term.attachCustomKeyEventHandler((event) => {
    if (on.keeps(event)) return false
    if (MAC || !event.ctrlKey || event.altKey || event.metaKey) return true
    const key = event.key.toLowerCase()
    // The browser's own paste follows, in the way the program asked for.
    if (key === 'v') return false
    if (key === 'c' && (event.shiftKey || term.hasSelection())) {
      if (event.type === 'keydown') { event.preventDefault(); if (copy()) term.clearSelection() }
      return false
    }
    return true
  })
  if (phone) {
    // The page has a field of its own, which phone keyboards get along with.
    term.textarea.tabIndex = -1
    term.textarea.readOnly = true
    term.textarea.setAttribute('aria-hidden', 'true')
    term.textarea.addEventListener('focus', () => on.focused())
  }

  const themed = new MutationObserver(() => { term.options.theme = appColours(host) })
  themed.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })

  const cell = () => {
    const drawn = term.element.querySelector('.xterm-screen').getBoundingClientRect()
    return { width: drawn.width / term.cols, height: drawn.height / term.rows, left: drawn.left, top: drawn.top }
  }
  return {
    term,
    cell,
    copy,
    /** How many letters and lines there is room for. */
    room(width, height) {
      const { width: w, height: h } = cell()
      return w > 0 && h > 0 ? { cols: Math.max(2, Math.floor(width / w)), rows: Math.max(1, Math.floor(height / h)) } : null
    },
    write: (bytes) => new Promise((resolve) => { term.write(bytes, resolve) }),
    reset: () => term.reset(),
    resize: (cols, rows) => { if (cols !== term.cols || rows !== term.rows) term.resize(cols, rows) },
    font(size) { term.options.fontSize = size },
    calm,
    dispose() { themed.disconnect(); term.dispose() },
  }
}
