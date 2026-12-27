import { useCallback, useEffect, useRef, useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import { BoxNotice } from './ComposerNotices.jsx'
import PickerMenu from './PickerMenu.jsx'
import { HarnessMark } from './brand-marks.jsx'
import { harnessLabel } from './harness-names.js'
import { firstWithRoom, laterLabel, limitLine, roomWords } from './chat-limit.js'
import { errorCopy } from './error-copy.js'
import { renderRoom } from './use-app-room.jsx'

// The line opens with its buttons in it. It does not wait longer than this for them.
const PATIENCE_MS = 1500
const LONGEST_TIMER = 2 ** 31 - 1

/// A chat its App stopped at a limit: when that ends, and the ways to go on
/// before. `api` is the chat's computer, or none for a window that only reads.
export default function LimitNotice({ chat, api, appName, canSwitch, onGoOn, onProblem }) {
  const { limit } = chat
  const since = limit?.since ?? null
  const [answer, setAnswer] = useState(null)
  const [waited, setWaited] = useState(false)
  // The line opened before the list of Apps came. Its buttons then keep their
  // places, whatever the list says.
  const early = useRef(false)
  const [menu, setMenu] = useState(null)
  const [remember, setRemember] = useState(false)
  const [busy, setBusy] = useState(false)
  const [now, setNow] = useState(Date.now)

  const read = useCallback(async (signal) => {
    try {
      const found = await api.chatLimit(chat.id, { signal })
      if (signal?.aborted) return
      const apps = Array.isArray(found?.apps) ? found.apps : []
      setAnswer((had) => ({ since, apps, always: found?.always ?? null, late: had?.since === since ? had.late : early.current }))
    } catch {
      // Without the list the line still says when the limit resets.
      if (!signal?.aborted) setAnswer((had) => (had?.since === since ? had : { since, apps: [], always: null, late: early.current }))
    }
  }, [api, chat.id, since])

  useEffect(() => {
    setMenu(null)
    setWaited(false)
    early.current = false
    if (since === null) return undefined
    const controller = new AbortController()
    if (api) void read(controller.signal)
    const timer = setTimeout(() => {
      early.current = true
      setWaited(true)
    }, api ? PATIENCE_MS : 0)
    return () => {
      controller.abort()
      clearTimeout(timer)
    }
  }, [api, read, since])

  // The words change when the limit resets, and when what is planned is near.
  const { reset, next } = limit ?? {}
  useEffect(() => {
    const left = [reset, next && next.at - 59_000].filter((at) => at > now).map((at) => at - now)
    if (!left.length) return undefined
    const timer = setTimeout(() => setNow(Date.now()), Math.min(...left, LONGEST_TIMER) + 50)
    return () => clearTimeout(timer)
  }, [reset, next, now])
  useEffect(() => { setNow(Date.now()) }, [limit])

  const known = answer?.since === since ? answer : null
  const open = Boolean(limit) && Boolean(known || waited)
  const line = limitLine(limit, appName, now)
  const later = laterLabel(limit, now)
  const apps = canSwitch && !next ? known?.apps ?? [] : []
  const late = canSwitch && !next && (known ? known.late : waited)
  const first = late ? null : firstWithRoom(apps)
  const act = async (action, app = null) => {
    if (busy) return
    setBusy(true)
    onProblem(null)
    try {
      await onGoOn(chat.id, action, app)
    } catch (err) {
      onProblem(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  const choose = async (id) => {
    setMenu(null)
    if (remember && known?.always !== id) {
      try {
        await api.setLimitSwitch(chat.harness, id)
      } catch (err) {
        onProblem(errorCopy(err))
        return
      }
    }
    await act('switch', id)
  }
  const toggleRemember = async () => {
    const on = !remember
    setRemember(on)
    if (on || !known?.always) return
    try {
      await api.setLimitSwitch(chat.harness, null)
      setAnswer((had) => had && { ...had, always: null })
    } catch (err) {
      setRemember(true)
      onProblem(errorCopy(err))
    }
  }

  const buttons = !api ? null : next ? (
    <button type="button" className="cv-notice-act" disabled={busy} onClick={() => act('cancel')}>Cancel</button>
  ) : (first || apps.length > 0 || late || later) && (
    <>
      {first && (
        <button type="button" className="cv-notice-act" disabled={busy} onClick={() => act('switch', first.id)}>
          Continue in {harnessLabel(first)}
        </button>
      )}
      {(apps.length > 0 || late) && (
        <button type="button" className={`cv-notice-act${first ? ' cv-notice-more' : ''}`} disabled={busy || !apps.length}
          aria-label={first ? 'Choose another App' : undefined} title="Choose another App"
          aria-haspopup="listbox" aria-expanded={Boolean(menu)} data-picker="limit"
          onClick={(event) => {
            if (menu) return setMenu(null)
            setRemember(Boolean(known?.always))
            setMenu(event.currentTarget)
            void read()
          }}>
          {!first && 'Other Apps'}<CaretDown size={11} aria-hidden="true" />
        </button>
      )}
      {later && <button type="button" className="cv-notice-act" disabled={busy} onClick={() => act('later')}>{later}</button>}
    </>
  )
  // What it said stays while the line folds away.
  const last = useRef(null)
  if (open) last.current = { line, buttons }
  const shown = open ? { line, buttons } : last.current

  return (
    <>
      <BoxNotice open={open} actions={shown?.buttons || null}>{shown?.line}</BoxNotice>
      {menu && open && apps.length > 0 && (
        <PickerMenu label="Continue in" portal place="above" hideSearch wide opener={menu}
          items={apps.map((app) => ({ id: app.id, name: harnessLabel(app), disabled: app.full, room: roomWords(app, now) }))}
          groups={null} selectedId={known?.always ?? ''} onClose={() => setMenu(null)} onChoose={choose}
          renderIcon={(app) => <HarnessMark harness={app.id} size={16} />}
          renderTrailing={renderRoom}
          footer={
            <label className="nc-footer-toggle">
              <input type="checkbox" checked={remember} onChange={toggleRemember} />
              Always do this when {appName} hits a limit
            </label>
          }
        />
      )}
    </>
  )
}
