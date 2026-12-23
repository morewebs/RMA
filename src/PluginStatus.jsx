// How a plugin's program says it is doing (its `status`), and the buttons it
// offers (`contributes.actions`): on its settings page, and as one line on its
// row under Plugins. Only a program sends a status, and asking for it never
// starts one.

import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useConsole } from './state/console.jsx'
import { openExternal } from './platform.js'
import { linkHost, pluginStanding, readStatus } from './plugin-runtime.js'
import { startPolling } from './web/poll.js'
import { errorCopy } from './error-copy.js'

const WORKING_MS = 1000
const RESTING_MS = 5000
// A little past the time a new part takes to unfold (--motion-unfold).
const UNFOLDED_MS = 280

/**
 * The daemon's newest answer for a plugin: undefined until the first one, null
 * when this computer cannot say. `refresh` asks again at once.
 */
export function usePluginStatus(plugin) {
  const { api } = useConsole()
  const { id } = plugin
  const on = plugin.enabled && plugin.runtime === 'process'
  const [answer, setAnswer] = useState(undefined)
  const polling = useRef(null)
  const working = readStatus(answer?.status)?.state === 'working'

  useEffect(() => setAnswer(undefined), [api, id, on])

  useEffect(() => {
    if (!on) return undefined
    let live = true
    const poll = startPolling(
      async () => {
        try {
          const next = await api.pluginStatus(id)
          if (live) setAnswer(next)
        } catch (err) {
          if (!live) return
          setAnswer((last) => last ?? null)
          // A daemon without the route has nothing to say later either.
          if (err?.status === 404) polling.current?.stop()
          else throw err
        }
      },
      { interval: working ? WORKING_MS : RESTING_MS },
    )
    polling.current = poll
    return () => {
      live = false
      poll.stop()
    }
  }, [api, id, on, working])

  return { answer: on ? answer : null, refresh: () => polling.current?.nudge() }
}

// Follows its contents' height, so what comes and goes moves what is below it
// smoothly. While it is not drawn there is no height to follow.
export function SmoothHeight({ children }) {
  const outer = useRef(null)
  const inner = useRef(null)
  useLayoutEffect(() => {
    const fit = () => {
      if (inner.current.getClientRects().length) outer.current.style.height = `${inner.current.offsetHeight}px`
    }
    fit()
    const observer = new ResizeObserver(fit)
    observer.observe(inner.current)
    return () => observer.disconnect()
  }, [])
  return (
    <div className="ps-smooth" ref={outer}>
      <div ref={inner}>{children}</div>
    </div>
  )
}

/** One plugin's actions: which is being asked about, which run, what came back. */
export function usePluginActions(plugin, onDone) {
  const { api } = useConsole()
  const [armed, setArmed] = useState(null)
  const [running, setRunning] = useState([])
  const [note, setNote] = useState(null)

  const run = async (action) => {
    setArmed(null)
    setNote(null)
    setRunning((now) => [...now, action.id])
    try {
      const reply = await api.pluginAction(plugin.id, action.id)
      const text = typeof reply?.message === 'string' ? reply.message.trim() : ''
      if (text) setNote({ id: action.id, text })
    } catch (err) {
      setNote({ id: action.id, text: errorCopy(err), failed: true })
    } finally {
      setRunning((now) => now.filter((id) => id !== action.id))
      onDone()
    }
  }
  const press = (action) => {
    if (!action.confirm) return run(action)
    setNote(null)
    setArmed((now) => (now === action.id ? null : action.id))
  }
  return { off: !plugin.enabled, armed, setArmed, running, note, run, press }
}

export function ActionButton({ action, actions }) {
  const busy = actions.running.includes(action.id)
  const asking = actions.armed === action.id
  const button = useRef(null)
  const asked = useRef(false)
  // Keeping things as they are takes the question away; the keyboard goes back
  // to the button that asked it.
  useEffect(() => {
    if (asked.current && !asking && document.activeElement === document.body) button.current?.focus({ preventScroll: true })
    asked.current = asking
  }, [asking])
  return (
    <button
      type="button"
      ref={button}
      className={action.danger ? 'pn-btn pn-btn--danger' : 'pn-btn'}
      disabled={actions.off || busy}
      aria-busy={busy || undefined}
      aria-expanded={action.confirm ? asking : undefined}
      onClick={() => actions.press(action)}
    >
      {action.label}
    </button>
  )
}

// The question before an action runs. Like an armed Remove, it is withdrawn by
// Escape, by the focus leaving, and by scrolling out of view; that last only
// once it has been seen, because it opens from no height.
function Confirm({ action, actions }) {
  const box = useRef(null)
  const button = useRef(null)
  const { setArmed } = actions
  useEffect(() => {
    button.current.focus({ preventScroll: true })
    let seen = false
    const observer = new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting) seen = true
      else if (seen) setArmed(null)
    })
    observer.observe(button.current)
    // Opened at the foot of the page it would be out of sight: once there is
    // room for it, it is brought into view.
    const timer = setTimeout(() => box.current.scrollIntoView({ block: 'nearest' }), UNFOLDED_MS)
    return () => {
      observer.disconnect()
      clearTimeout(timer)
    }
  }, [setArmed])
  return (
    <div
      className="ps-confirm"
      ref={box}
      role="group"
      aria-label={action.label}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setArmed(null)
      }}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return
        e.preventDefault()
        e.stopPropagation()
        setArmed(null)
      }}
    >
      <p role="alert">{action.confirm}</p>
      <div className="pn-actions">
        <button type="button" className="pn-btn" onClick={() => setArmed(null)}>
          Cancel
        </button>
        <button
          type="button"
          className={action.danger ? 'pn-btn pn-btn--danger' : 'pn-btn'}
          ref={button}
          onClick={() => actions.run(action)}
        >
          {action.label}
        </button>
      </div>
    </div>
  )
}

/** Below the buttons: the question before one runs, then what it answered. */
export function ActionFollowUp({ list, actions }) {
  const { armed, note } = actions
  const action = list.find((a) => a.id === armed)
  const said = note && list.some((a) => a.id === note.id) ? note : null
  return (
    <>
      {action && <Confirm key={action.id} action={action} actions={actions} />}
      {said && (
        <p className={said.failed ? 'pn-error ps-note' : 'ps-note'} role={said.failed ? 'alert' : 'status'}>
          {said.text}
        </p>
      )}
    </>
  )
}

function StatusLink({ link }) {
  const [note, setNote] = useState(null)
  useEffect(() => setNote(null), [link.url, link.code])
  const open = async () => {
    setNote(null)
    try {
      if (!(await openExternal(link.url))) setNote('Your browser blocked the page. Allow pop-ups, then try again.')
    } catch (err) {
      setNote(errorCopy(err))
    }
  }
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(link.code)
      setNote('Code copied.')
    } catch {
      setNote('Could not copy the code. Select it and copy it yourself.')
    }
  }
  return (
    <div className="ps-link">
      <button type="button" className="pn-btn" title={link.url} onClick={open}>
        {link.label}
      </button>
      <span className="ps-link-host">Opens {linkHost(link.url)}</span>
      {link.code && (
        <span className="ps-link-code">
          Code <code>{link.code}</code>
          <button type="button" className="pn-btn" aria-label="Copy the code" onClick={copy}>
            Copy
          </button>
        </span>
      )}
      <span className="ps-link-note" role="status">{note}</span>
    </div>
  )
}

/**
 * The strip at the top of a plugin's settings. A plugin that is set up from
 * here always has one, at a height its usual words fit; any other gets one
 * when its program says something.
 */
export function PluginStatusStrip({ plugin, ui, answer, actions, moment, followUp }) {
  const said = plugin.enabled ? readStatus(answer?.status) : null
  if (!ui.setUp && !said) return <SmoothHeight />
  // Nothing is claimed before the first answer; the space is already kept.
  const standing = answer === undefined ? null : pluginStanding(plugin, answer)
  const progress = said?.progress ?? null
  return (
    <SmoothHeight>
      <section className="ps-status" data-state={standing?.state} aria-label="Status">
        <div className="ps-status-main">
          <span className="ps-dot" aria-hidden="true" />
          <div className="ps-status-text">
            <p className="ps-status-title" role="status">{standing?.title}</p>
            <p className="ps-status-detail">{standing?.detail}</p>
          </div>
          {moment.length > 0 && (
            <div className="pn-actions">
              {moment.map((action) => (
                <ActionButton key={action.id} action={action} actions={actions} />
              ))}
            </div>
          )}
        </div>
        <div className="ps-progress">
          {progress !== null && (
            <div
              className="ps-progress-bar"
              role="progressbar"
              aria-label={standing.title}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(progress * 100)}
              style={{ transform: `scaleX(${progress})` }}
            />
          )}
        </div>
        {said?.link && <StatusLink link={said.link} />}
        <ActionFollowUp list={followUp} actions={actions} />
      </section>
    </SmoothHeight>
  )
}

/** The same in one line, on the plugin's row under Plugins. */
export function PluginStatusLine({ plugin, setUp, onSetUp }) {
  const { answer } = usePluginStatus(plugin)
  const said = plugin.enabled ? readStatus(answer?.status) : null
  // The row has its own words for a program that stopped by itself.
  const waiting = !said && plugin.process?.state === 'waiting'
  const kept = setUp && plugin.enabled && !waiting
  const standing = said ?? (kept && answer !== undefined ? pluginStanding(plugin, answer) : null)
  return (
    <SmoothHeight>
      {(standing || kept) && (
        <div className="ps-line" data-state={standing?.state}>
          <span className="ps-dot" aria-hidden="true" />
          <span className="ps-line-text" title={standing?.detail ?? undefined}>
            <span role="status">{standing?.title}</span>
            {said?.progress != null && ` ${Math.round(said.progress * 100)}%`}
            {standing?.detail && ` - ${standing.detail}`}
          </span>
          {said?.state === 'needs_setup' && onSetUp && (
            <button type="button" className="ps-default" onClick={onSetUp}>
              Set up
            </button>
          )}
        </div>
      )}
    </SmoothHeight>
  )
}
