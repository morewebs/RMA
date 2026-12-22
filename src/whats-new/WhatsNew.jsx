// Mounted once in the desktop main window. After an update it waits for a quiet
// moment, shows what the release brought, then the totals so far.

import { useEffect, useRef, useState } from 'react'
import * as glyphs from './glyphs.js'
import { X } from '@phosphor-icons/react'
import { version } from '../../package.json'
import { useDialog } from '../dialog-focus.js'
import { createRecapClient } from '../features/recap/client.js'
import { signalRows } from '../features/notify/signals.js'
import { formatNumber, language, t, tn } from '../i18n/index.js'
import { hasTauri, isMobile, openExternal } from '../platform.js'
import { formatDuration } from '../recap-summary.js'
import { updateConsent } from '../updates.js'
import { useConsole } from '../state/console.jsx'
import { SUPPORT_URL } from '../support.js'
import { startWhatsNew } from './controller.js'
import releases from './whats-new.json'
import { SEEN_KEY, decideOnLaunch, entryFor, iconName, localized, releasePage, soFar, usedBefore } from './whats-new.js'
import '../devices.css'
import './whats-new.css'

const read = (key) => {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}
const remember = () => {
  try {
    localStorage.setItem(SEEN_KEY, version)
  } catch {
    /* storage unavailable: the next launch decides again */
  }
}

// Read as the console loads, before a first-run guide can set it.
const ONBOARDED_AT_START = typeof localStorage !== 'undefined' && read('openremote-onboarded') === '1'
const desktop = hasTauri && !isMobile

function chipText({ id, value }) {
  const count = formatNumber(value)
  if (id === 'sessions') return tn('{count} turn', '{count} turns', value, { count })
  if (id === 'time') return t('{time} with Apps', { time: formatDuration(value) })
  if (id === 'lines') return tn('{count} line added', '{count} lines added', value, { count })
  if (id === 'decisions') return tn('{count} decision answered', '{count} decisions answered', value, { count })
  if (id === 'words') return tn('{count} word dictated', '{count} words dictated', value, { count })
  if (id === 'saved') return t('{time} saved', { time: formatDuration(value) })
  return tn('{count} call', '{count} calls', value, { count })
}

export default function WhatsNew({ busy = false }) {
  const { api, sessions, sessionsAnswered, chats, archived, devices, thisDevice } = useConsole()
  const [open, setOpen] = useState(false)
  const [history, setHistory] = useState(null)
  const live = useRef({})
  live.current = {
    busy,
    waiting: signalRows({ sessions, chats, archived, devices, thisDevice }).some((row) => row.attention),
  }
  const ready = desktop && Boolean(api?.ready) && sessionsAnswered

  useEffect(() => {
    if (!ready) return
    let stopped = false
    let stop = () => {}
    async function decide() {
      let found = null
      try {
        found = await createRecapClient(api).history(0)
      } catch {
        /* no history to read: only the local traces count */
      }
      if (stopped) return
      setHistory(found)
      const decision = decideOnLaunch({
        lastSeen: read(SEEN_KEY),
        current: version,
        hasEntry: Boolean(entryFor(releases, version)),
        usedBefore: usedBefore({
          consent: updateConsent() ?? read('openremote-check-updates'),
          onboarded: ONBOARDED_AT_START,
          turns: found?.turns.length,
          decisions: found?.decisions.length,
        }),
      })
      if (decision.record) remember()
      if (!decision.show) return
      stop = startWhatsNew({
        quiet: () => !live.current.busy && !live.current.waiting && !document.hidden
          && !document.querySelector('[aria-modal="true"]'),
        show: () => {
          remember()
          setOpen(true)
        },
      })
    }
    decide()
    return () => {
      stopped = true
      stop()
    }
  }, [ready, api])

  if (!open) return null
  return <Card entry={entryFor(releases, version)} history={history} onClose={() => setOpen(false)} />
}

function Card({ entry, history, onClose }) {
  const [step, setStep] = useState(1)
  const panelRef = useRef(null)
  useDialog(panelRef, onClose)
  const chips = soFar(history ?? {})
  const title = step === 1 ? t("You're on RMA {version}", { version: entry.version }) : t('Your RMA so far')
  return (
    <div className="dv-modal-backdrop">
      <div className="dv-modal wn-modal" ref={panelRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={title}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">{title}</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} aria-label={t('Close')}>
            <X size={14} weight="bold" />
          </button>
        </div>
        <div className="wn-body" key={step}>
          {step === 1 ? (
            <ul className="wn-items">
              {entry.items.map((item) => {
                const Glyph = glyphs[iconName(item.icon)]
                return (
                  <li key={item.title.en}>
                    <Glyph size={20} aria-hidden="true" />
                    <div>
                      <div className="pn-name">{localized(item.title, language())}</div>
                      <div className="pn-detail">{localized(item.detail, language())}</div>
                    </div>
                  </li>
                )
              })}
            </ul>
          ) : (
            <>
              {chips.length > 0 && (
                <ul className="wn-chips">{chips.map((chip) => <li key={chip.id}>{chipText(chip)}</li>)}</ul>
              )}
              <p className="pn-detail">{t('Thanks for using RMA.')}</p>
              {SUPPORT_URL && <p className="pn-detail">{t('If it saves you time, you can support its work.')}</p>}
            </>
          )}
        </div>
        <div className="wn-actions">
          {step === 1 ? (
            <>
              <button type="button" className="pn-btn" onClick={() => openExternal(releasePage(entry.version)).catch(() => {})}>{t('All changes')}</button>
              <button type="button" className="pn-btn wn-primary" onClick={() => setStep(2)}>{t('Next')}</button>
            </>
          ) : SUPPORT_URL ? (
            <>
              <button type="button" className="pn-btn" onClick={onClose}>{t('OK')}</button>
              <button type="button" className="pn-btn wn-primary" onClick={() => openExternal(SUPPORT_URL).catch(() => {})}>{t('Support RMA')}</button>
            </>
          ) : (
            <button type="button" className="pn-btn wn-primary" onClick={onClose}>{t('OK')}</button>
          )}
        </div>
      </div>
    </div>
  )
}
