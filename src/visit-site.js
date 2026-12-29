// Opens an address an App or a terminal wrote. A localhost address of another
// machine is a site there, so it is opened on this computer first (sites.js).

import { requestApp } from './app-requests.js'
import { requestBrowser } from './browser-placement.js'
import { browserCall, getState, subscribe } from './browser-store.js'
import { hasTauri, isIOS, isMobile, openExternal } from './platform.js'
import { loadPrefs } from './settings.js'
import { createSites, localPort, siteTrouble } from './sites.js'
import { toastStore } from './toasts.js'

/** A machine that sleeps lightly takes a few seconds to answer. */
const PATIENCE = { timeoutMs: 20_000 }
const KEY = 'site'

const sites = createSites({
  call: (method, path, body) => browserCall(method, path, body, PATIENCE),
  tabs: { open: () => getState().tabs, subscribe },
})

/** Whether RMA here has a browser of its own. */
export const hasBrowser = hasTauri && !isIOS
const isWeb = () => Boolean(globalThis.window?.__OPENREMOTE_WEB__)
/** A browser tab cannot listen on this computer, so the web console opens no sites. */
export const opensSites = () => !isWeb()

/** The site of a tab that is about to load `address`, if it has one. */
export const siteReady = (address) => (hasTauri ? sites.ready(address) : Promise.resolve())

/** Says it in the corner. `null` takes it back. */
const inCorner = (note) => (note ? toastStore.push({ key: KEY, ...note }) : toastStore.dismissKey(KEY))

async function show(address, { chatId, beside, say }) {
  if (beside && hasBrowser) return requestBrowser({ chatId, url: address })
  const opened = await openExternal(address)
  // A browser holds back a window that opens a moment after the press.
  if (!opened) say({ title: `${new URL(address).host} is ready`, actions: [{ label: 'Open', run: () => void openExternal(address) }] })
  return undefined
}

/**
 * `machine` is where the address was written, null for this computer. `beside`
 * opens it in RMA's own browser, else it goes where links go. `say` shows what
 * there is to say about it, `{ title, body, tone, actions }`.
 */
export async function visit(address, { machine = null, name = null, chatId = null, beside = loadPrefs().open_links_in === 'browser', say = inCorner } = {}) {
  const port = localPort(address)
  if (!machine || !port) {
    if (port && hasTauri) await sites.giveBack(address)
    return show(address, { chatId, beside, say })
  }
  if (!opensSites()) {
    say({ title: `localhost:${port} runs on ${name}`, body: 'Open this in the RMA app on a computer or a phone to see it.' })
    return undefined
  }
  try {
    const site = await sites.open(machine, address, { elsewhere: !(beside && hasBrowser) })
    say(null)
    if (site.moved) {
      say({ title: `Open as ${new URL(site.address).host}`, body: `Port ${port} is in use on this ${isMobile ? 'phone' : 'computer'}.` })
    }
    return await show(site.address, { chatId, beside, say })
  } catch (error) {
    const { title, body = null, machines = null } = siteTrouble(error, { port, name })
    say({
      tone: 'red', title, body,
      ...(machines ? { actions: [{ label: machines, run: () => requestApp('machine', { id: machine }) }] } : {}),
    })
    return undefined
  }
}

/** For the links in an App's reply or anything else a machine wrote. */
export function followsSites({ machine, name, chatId }) {
  return (event) => {
    if (event.defaultPrevented || event.button) return
    const address = event.target.closest?.('a[href]')?.getAttribute('href')
    if (!address || !localPort(address)) return
    event.preventDefault()
    void visit(address, { machine, name, chatId })
  }
}
