// Where an rma:// link lands. A link only ever opens a page: it changes no
// setting, starts nothing and answers nothing. No shell registers the scheme
// yet; this is the table it is to use.

import { SECTIONS } from './settings-search.js'

export const ROUTES = Object.freeze({
  plans: 'plans', offers: 'plans', pricing: 'plans',
  cloud: 'cloud',
  team: 'bot-gallery', hire: 'bot-gallery',
  results: 'bot-results',
  memory: 'memory-search',
  bots: 'bots',
  machines: 'machines',
  'whats-new': 'whats-new',
})

/**
 * `{ route, section? }` for a known page, `{ route: null }` for a link that
 * only shows the window (unknown ones, and sign-in or pairing, which no link
 * may start), or null for something that is not an RMA link.
 */
export function appLink(url) {
  const found = /^rma:(?:\/\/)?([^?#]*)/i.exec(String(url ?? '').trim())
  if (!found) return null
  const path = found[1].replace(/^\/+|\/+$/g, '').toLowerCase()
  if (Object.hasOwn(ROUTES, path)) return { route: ROUTES[path] }
  const [head, section, ...more] = path.split('/')
  if (head === 'settings' && !more.length && SECTIONS.some((each) => each.id === section)) {
    return { route: 'settings', section }
  }
  return { route: null }
}
