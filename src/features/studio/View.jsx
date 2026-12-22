import { useEffect, useMemo, useState } from 'react'
import { companionState } from '../../companion/mood.js'
import { setCompanionPrefs } from '../../companion/prefs.js'
import { useCompanionPrefs } from '../../companion/use-prefs.js'
import { errorCopy } from '../../error-copy.js'
import { t, tn } from '../../i18n/index.js'
import { attentionForSession, needsYou } from '../../needs-you.js'
import { isMobile } from '../../platform.js'
import { addDays } from '../../recap-summary.js'
import { useConsole } from '../../state/console.jsx'
import { createRecapClient } from '../recap/client.js'
import StudioDoor from './StudioDoor.jsx'
import StudioScene from './StudioScene.jsx'
import StudioSwitches from './StudioSwitches.jsx'
import { codedLabel, face, HISTORY_DAYS, isBusyRow, plant, spot, today } from './studio.js'
import './studio.css'

const REFRESH_MS = 60_000

// The recap history, read every minute while the window can be seen.
function useHistory(api) {
  const [state, setState] = useState({ history: null, error: null })
  useEffect(() => {
    if (!api?.ready) return undefined
    const controller = new AbortController()
    const read = () => {
      if (document.visibilityState === 'hidden') return
      createRecapClient(api).history(Math.floor(+addDays(new Date(), -HISTORY_DAYS) / 1000), controller.signal).then(
        (history) => { if (!controller.signal.aborted) setState({ history, error: null }) },
        (error) => { if (!controller.signal.aborted) setState((s) => ({ ...s, error })) },
      )
    }
    read()
    const every = setInterval(read, REFRESH_MS)
    document.addEventListener('visibilitychange', read)
    return () => {
      controller.abort()
      clearInterval(every)
      document.removeEventListener('visibilitychange', read)
    }
  }, [api])
  return state
}

function Studio({ prefs, onOpenChat }) {
  const { api, sessions, chats, devices, thisDevice } = useConsole()
  const { history, error } = useHistory(api)

  const rows = useMemo(() => (sessions ?? []).filter((s) => !s.archived).map((session) => {
    const live = chats?.[session.id]
    const elsewhere = session.executor && session.executor !== thisDevice
    return {
      id: session.id,
      harness: session.harness,
      status: live?.status ?? session.status,
      attention: attentionForSession(session, live),
      updatedAt: session.updated_at ?? 0,
      offline: Boolean(elsewhere && !devices?.find((d) => d.id === session.executor)?.online),
    }
  }), [sessions, chats, devices, thisDevice])

  const waiting = needsYou(rows)
  const first = waiting.chats[0] ?? null
  const working = rows.filter((r) => !r.offline && isBusyRow(r)).sort((a, b) => b.updatedAt - a.updatedAt)[0] ?? null
  const where = spot({ waiting: Boolean(first), busy: Boolean(working), useDoor: prefs.door })
  const focus = first && where === 'desk'
    ? { chat: first, attention: { kind: first.attention?.kind } }
    : { chat: working }
  const state = face(where, { requestKind: first?.attention?.kind, focusState: companionState(focus) })
  const day = today(history?.prefs.enabled === false ? null : history, new Date())

  const stats = [
    [t('Coded with agents'), day ? codedLabel(day.minutes) : '–', null],
    [t('Approvals'), day ? String(day.allowed) : '–', day?.denied ? tn('{count} denied', '{count} denied', day.denied) : null],
    [t('Streak'), day ? String(day.streak) : '–', t('days in a row')],
  ]

  return (
    <>
      <StudioScene
        where={where}
        faceState={state}
        typing={where === 'desk' && Boolean(working)}
        waiting={Boolean(first)}
        weather="clear"
        dayNight={prefs.dayNight}
        stage={plant(day?.streak ?? 0)}
        coded={day?.minutes ? codedLabel(day.minutes) : ''}
        streakText={day?.streak ? tn('{count}-day streak', '{count}-day streak', day.streak) : ''}
      />
      {/* The card's room is kept while nobody waits, so nothing below moves. */}
      <div className="stu-slot">
        {prefs.door && first ? <StudioDoor row={first} count={waiting.count} onOpenChat={onOpenChat} /> : null}
      </div>
      <dl className="stu-stats">
        {stats.map(([label, value, note]) => (
          <div className="stu-stat" key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
            <dd className="stu-note">{note}</dd>
          </div>
        ))}
      </dl>
      <div className="stu-feedback" role="status">
        {error ? errorCopy(error) : history?.prefs.enabled === false ? t('These numbers need the weekly review, which is off.') : null}
      </div>
    </>
  )
}

export default function View({ onOpenChat }) {
  const prefs = useCompanionPrefs()
  const [refused, setRefused] = useState(false)

  if (isMobile) {
    return (
      <div className="panel stu-panel">
        <div className="stu-body">
          <h1 className="stu-title">{t('Studio')}</h1>
          <p className="stu-intro">{t('The Studio is part of RMA on a computer.')}</p>
        </div>
      </div>
    )
  }

  return (
    <div className="panel stu-panel">
      <div className="stu-body">
        <h1 className="stu-title">{t('Studio')}</h1>
        {prefs.studio ? (
          <>
            <Studio prefs={prefs} onOpenChat={onOpenChat} />
            <StudioSwitches />
          </>
        ) : (
          <div className="stu-intro">
            <p>{t('A room for the companion. Nothing is drawn or read until you turn it on.')}</p>
            <ul>
              <li>{t('The bed: where it sleeps while nothing is running.')}</li>
              <li>{t('The desk: where it sits while a chat works.')}</li>
              <li>{t('The door: where it waits when a chat needs your answer.')}</li>
              <li>{t('The window: day and night.')}</li>
              <li>{t('The clock and the plant: time coded today, and your days in a row.')}</li>
            </ul>
            <button type="button" className="pn-btn stu-primary" onClick={() => setRefused(!setCompanionPrefs({ studio: true }))}>
              {t('Turn on the Studio')}
            </button>
            <div className="pn-detail" role="status">{refused ? t('This browser would not keep the choice.') : null}</div>
          </div>
        )}
      </div>
    </div>
  )
}
