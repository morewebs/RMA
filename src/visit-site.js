// Opens an address an App or a terminal wrote. A localhost address of another
// machine is a site there, so it is opened on this computer first (sites.js).

import { requestApp } from './app-requests.js'
import { requestBrowser } from './browser-placement.js'
import { browserCall, getState, subscribe } from './browser-store.js'
import { hasTauri, isIOS, openExternal } from './platform.js'
import { loadPrefs } from './settings.js'
import { createSites, localPort, siteTrouble } from './sites.js'
import { toastStore } from './toasts.js'

/** A machine that sleeps lightly takes a few seconds to answer. */
const PATIENCE = { timeoutMs: 20_000 }
const KEY = 'site'

const sites = createSites({
  call: (method, path, body) => browserCall(method, path, body, PATIENCE),
  tabs: { addresses: () => getState().tabs.map((tab) => tab.url).filter(Boolean), subscribe },
})

/** Whether RMA here has a browser of its own. */
export const hasBrowser = hasTauri && !isIOS
const isWeb = () => Boolean(globalThis.window?.__OPENREMOTE_WEB__)
/** A browser tab cannot listen on this computer, so the web console opens no sites. */
export const opensSites = () => !isWeb()

/** The site of a tab that is about to load `address`, if it has one. */
export const siteReady = (address) => (hasTauri ? sites.ready(address) : Promise.resolve())

async function show(address, { chatId, beside }) {
  if (beside && hasBrowser) return requestBrowser({ chatId, url: address })
  const opened = await openExternal(address)
  // A browser holds back a window that opens a moment after the press.
  if (!opened) toastStore.push({ key: KEY, title: `${new URL(address).host} is ready`, actions: [{ label: 'Open', run: () => void openExternal(address) }] })
  return undefined
}

/**
 * `machine` is where the address was written, null for this computer. `beside`
 * opens it in RMA's own browser, else it goes where links go.
 */
export async function visit(address, { machine = null, name = null, chatId = null, beside = loadPrefs().open_links_in === 'browser' } = {}) {
  const port = machine ? localPort(address) : null
  if (!port) return show(address, { chatId, beside })
  if (!opensSites()) {
    toastStore.push({ key: KEY, title: `localhost:${port} runs on ${name}`, body: 'Open this in the RMA app on a computer or a phone to see it.' })
    return undefined
  }
  try {
    const site = await sites.open(machine, address)
    toastStore.dismissKey(KEY)
    if (site.moved) {
      toastStore.push({ key: KEY, title: `Open as ${new URL(site.address).host}`, body: `Port ${port} is in use on this computer.` })
    }
    return await show(site.address, { chatId, beside })
  } catch (error) {
    const { title, body = null, update = false } = siteTrouble(error, { port, name })
    toastStore.push({
      key: KEY, tone: 'red', title, body,
      ...(update ? { actions: [{ label: 'Update it in Machines', run: () => requestApp('machine', { id: machine }) }] } : {}),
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
