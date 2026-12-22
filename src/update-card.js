// What the update card says and offers, as data. UpdateCard.jsx draws it.

import { t, tn } from './i18n/index.js'
import { headline } from './update-schedule.js'

/** Whether a dialog holds the window. */
export const dialogOpen = (doc = document) => Boolean(doc.querySelector('[aria-modal="true"]'))

/** Whether an offer may appear now. One the person asked for always may, unless a request waits. */
export function mayOffer({ offer, pendingDecision = false, busy = false }) {
  if (!offer || pendingDecision) return false
  return offer === 'show' || !busy
}

export const installError = ({ error = null, failed = null }) => (failed === 'install' ? error : null)

export function cardModel({ offer, available = null, installing = false, error = null, runningChats = 0 }) {
  const button = (id, label) => ({ id, label })
  if (error && available) {
    return { state: 'error', title: t("The update didn't install"), detail: error, chats: null, buttons: [button('page', t('Open the release page')), button('dismiss', t('OK'))] }
  }
  if (offer === 'ask') {
    return { state: 'asking', title: t('Tell you when a new version of RMA is out?'), detail: t('RMA asks GitHub every 6 hours. Nothing about you is sent.'), chats: null, buttons: [button('yes', t('Yes, tell me')), button('no', t('No thanks'))] }
  }
  if (!available) return null
  const title = t('RMA {version} is out', { version: available.version })
  const detail = headline(available.notes) ?? ''
  const running = Math.max(0, Math.floor(Number(runningChats) || 0))
  const chats = running
    ? tn('{count} chat is running. It stops while RMA restarts.', '{count} chats are running. They stop while RMA restarts.', running, { count: running })
    : null
  if (installing) return { state: 'installing', title, detail: t("Installing. The app restarts when it's done."), chats: null, buttons: [] }
  if (available.can_install === true) {
    return { state: 'install', title, detail, chats, buttons: [button('install', t('Update now')), button('page', t("What's new")), button('later', t('Later'))] }
  }
  return { state: 'page', title, detail, chats: null, buttons: [button('page', t('Open the release page')), button('later', t('Later'))] }
}
