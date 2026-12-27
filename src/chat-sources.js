// Where a reply's web links stand in the chat's record: which pages a tool
// really opened, and which only turned up in a search. Nothing here judges
// whether a page supports a sentence; it only says what the record shows.

import { isShowTool } from './chat-shown.js'

/** A link's site, as a person says it. */
export function siteOf(url) {
  try {
    return new URL(url).hostname.replace(/^www\./, '')
  } catch {
    return ''
  }
}

/** The rest of a link after its site, readable. */
export function pathOf(url) {
  try {
    const { pathname, search } = new URL(url)
    return pathname === '/' && !search ? '' : decodeURI(`${pathname}${search}`)
  } catch {
    return ''
  }
}

/** Whether an address is a page others can read: not this computer's own. */
export function isSource(url) {
  const site = siteOf(url)
  if (!site || site.startsWith('[') || !site.includes('.')) return false
  return !/(^|\.)(localhost|local|internal|test)$/.test(site) && !/^(127|10|0|192\.168|169\.254|172\.(1[6-9]|2\d|3[01]))\./.test(site)
}

/** One address in the form two mentions of it share. */
export function sameAddress(url) {
  try {
    const at = new URL(url)
    at.hash = ''
    at.hostname = at.hostname.replace(/^www\./, '')
    return at.href.replace(/\/$/, '')
  } catch {
    return String(url)
  }
}

const ADDRESS = /https?:\/\/[^\s"'<>\\)\]}|]+/g
const addressesIn = (text) => (String(text ?? '').match(ADDRESS) ?? []).map((url) => sameAddress(url.replace(/[.,;:!?*`]+$/, '')))
const FETCHES = /\b(curl|wget|iwr|irm|invoke-webrequest|invoke-restmethod)\b/i

const read = new WeakMap()

/** What one finished step says of web addresses: opened, or only found. */
export function addressesOf(tool) {
  if (tool?.kind !== 'tool' || tool.result == null || isShowTool(tool.name)) return null
  const known = read.get(tool)
  if (known) return known
  const input = tool.input && typeof tool.input === 'object' ? tool.input : {}
  const opened = new Set()
  if (tool.state !== 'failed') {
    for (const given of [input.url, input.uri, ...(Array.isArray(input.urls) ? input.urls : [])]) {
      if (typeof given === 'string') for (const url of addressesIn(given)) opened.add(url)
    }
    if (typeof input.command === 'string' && FETCHES.test(input.command)) {
      for (const url of addressesIn(input.command)) opened.add(url)
    }
    // Codex's search says which pages it went to.
    if (tool.name === 'web_search') {
      for (const [, url] of tool.result.matchAll(/^Opened (\S+)$/gm)) opened.add(sameAddress(url))
    }
  }
  const found = new Set(addressesIn(tool.result))
  const said = { opened, found }
  read.set(tool, said)
  return said
}

/**
 * How the record knows an address, from the steps before the reply that
 * names it: 'opened', 'found', or null when nothing in the chat shows it.
 */
export function trailOf(timeline, replyId, url) {
  const address = sameAddress(url)
  let trail = null
  for (const item of timeline ?? []) {
    if (item.id === replyId) break
    const said = addressesOf(item)
    if (said?.opened.has(address)) return 'opened'
    if (said?.found.has(address)) trail = 'found'
  }
  return trail
}

export const TRAIL_WORDS = { opened: 'Opened in this chat', found: 'Found in this chat' }
