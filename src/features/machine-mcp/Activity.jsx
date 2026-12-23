import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { CaretRight } from '@phosphor-icons/react'
import { parseDiff } from './diff.js'
import Row from './Row.jsx'
import { ACTIVITY_MOST, ACTIVITY_PAGE, duration, entryView, problem, when } from './view.js'

const SIGN = { add: '+', del: '-' }
const SPOKEN = { add: 'Added: ', del: 'Removed: ' }

function Diff({ rows }) {
  return (
    <div className="mm-diff pv" tabIndex={0} role="region" aria-label="What changed">
      <div className="mm-diff-lines">
        {rows.map((row, index) => row.kind === 'gap' || row.kind === 'note'
          ? <div key={index} className="mm-line" data-kind={row.kind}>{row.text || 'Unchanged lines'}</div>
          : (
            <div key={index} className="mm-line" data-kind={row.kind}>
              <span className="mm-num" aria-hidden="true">{row.old}</span>
              <span className="mm-num" aria-hidden="true">{row.new}</span>
              <span className="mm-sign" aria-hidden="true">{SIGN[row.kind]}</span>
              <code>{SPOKEN[row.kind] && <span className="mm-spoken">{SPOKEN[row.kind]}</span>}{row.text}</code>
            </div>
          ))}
      </div>
    </div>
  )
}

/** What a running command prints. The newest line stays in view unless somebody scrolled up. */
function LiveOutput({ text }) {
  const box = useRef(null)
  const following = useRef(true)
  useLayoutEffect(() => {
    if (following.current) box.current.scrollTop = box.current.scrollHeight
  }, [text])
  const onScroll = () => {
    const { scrollTop, scrollHeight, clientHeight } = box.current
    following.current = scrollHeight - scrollTop - clientHeight < 24
  }
  return <pre className="mm-output pv" data-live="" ref={box} onScroll={onScroll} tabIndex={0} aria-label="Output">{text || 'No output yet.'}</pre>
}

function Detail({ entry, detail, live, error, busy, onRetry, onUndo, undoNote }) {
  const rows = useMemo(() => parseDiff(detail?.diff), [detail?.diff])
  if (!detail) {
    return <div className="mm-detail"><p className="mm-note" data-bad="" role="alert">{error}</p><div><button type="button" className="pn-btn" onClick={onRetry}>Try again</button></div></div>
  }
  // The row may have cut these short.
  const whole = detail.command || entry.path || entry.summary
  const nothing = !live && !rows.length && !detail.output
  const cut = detail.cut ? 'This was too long to show in full.' : null
  return (
    <div className="mm-detail">
      {whole && whole !== entry.summary && <p className="mm-full pv">{whole}</p>}
      {rows.length > 0 && <Diff rows={rows} />}
      {live ? <LiveOutput text={detail.output || (entry.status === 'running' ? '' : 'It printed nothing.')} />
        : detail.output && <pre className="mm-output pv" tabIndex={0} aria-label="Output">{detail.output}</pre>}
      {/* Always there for a live one, which is read again and again. */}
      {live ? <p className="mm-note" data-bad={error ? '' : undefined} role="status">{error ?? cut}</p>
        : cut && <p className="pn-detail">{cut}</p>}
      {nothing && <p className="pn-detail">There is nothing more to show for this one.</p>}
      {entry.undo !== 'none' && (
        <div className="mm-undo">
          <button type="button" className="pn-btn" disabled={entry.undo === 'undone'} aria-disabled={busy || undefined} onClick={onUndo}>
            {entry.undo === 'undone' ? 'Undone' : 'Undo this change'}
          </button>
          <p className="mm-note" data-bad={undoNote?.bad ? '' : undefined} role="status">
            {undoNote?.text ?? (entry.undo === 'undone'
              ? 'The file is back to how it was before this change.'
              : 'Puts the file back to how it was. Works only while nothing else has changed it since.')}
          </p>
        </div>
      )}
    </div>
  )
}

function Entry({ entry, now, live }) {
  const { client, act, busy, note, setOpen, updateEntry } = live
  const [open, toggle] = useState(false)
  const [loading, setLoading] = useState(false)
  const [detail, setDetail] = useState(null)
  const [error, setError] = useState(null)
  // One that was running when it was opened keeps the same box when it ends.
  const [wasRunning, setWasRunning] = useState(false)
  const request = useRef(null)
  const view = entryView(entry)
  const undoAt = `undo-${entry.id}`

  const load = async () => {
    request.current?.abort()
    const controller = new AbortController()
    request.current = controller
    try {
      const next = await client.entry(entry.id, controller.signal)
      if (controller.signal.aborted) return
      setDetail(next)
      setError(null)
      updateEntry(next)
    } catch (problemFound) {
      if (!controller.signal.aborted) setError(problem(problemFound))
    }
  }

  // The list says when an entry moved on; a running one is read on each beat.
  const beat = entry.status === 'running' ? now : 0
  const first = useRef(true)
  useEffect(() => {
    if (first.current) { first.current = false; return }
    if (open) void load()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [entry.status, entry.undo, beat])
  useEffect(() => {
    setOpen(entry.id, open)
    return () => setOpen(entry.id, false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, entry.id])
  useEffect(() => () => request.current?.abort(), [])

  // Opens once there is something to show, so it unfolds in one movement.
  const press = async () => {
    if (open) { toggle(false); return }
    if (loading) return
    setLoading(true)
    setWasRunning(entry.status === 'running')
    await load()
    setLoading(false)
    toggle(true)
  }

  const undo = async () => {
    // A read that began before the undo would put the old answer back.
    request.current?.abort()
    const failure = await act(undoAt, undoAt, async (on) => updateEntry(await on.undo(entry.id)))
    if (failure) void load()
  }

  return (
    <Row className="mm-entry" keep={entry.id} open={open} settled={live.settled}>
      <button type="button" className="mm-row" aria-expanded={open} aria-controls={`mm-detail-${entry.id}`} aria-busy={loading || undefined} onClick={press}>
        <CaretRight size={12} weight="bold" className="mm-caret" aria-hidden="true" />
        <span className="mm-what">
          <span className="mm-summary"><span className="mm-verb">{view.verb}</span> <code className="pv">{entry.summary}</code></span>
          <span className="mm-meta">
            <span className="pv">{entry.agent}</span>
            <span>{when(entry.at, now)}</span>
            {view.ran && entry.durationMs != null && entry.status !== 'running' && <span>took {duration(entry.durationMs)}</span>}
          </span>
        </span>
        <span className="mm-changes">
          {view.changes && <><span data-kind="add"><span className="mm-spoken">Lines added: </span>+{view.changes.added}</span><span data-kind="del"><span className="mm-spoken">Lines removed: </span>-{view.changes.removed}</span></>}
        </span>
        <span className="mm-status" data-tone={view.tone}>{view.status}</span>
      </button>
      <div className="mm-unfold" id={`mm-detail-${entry.id}`} inert={!open}>
        <div>
          {(detail || error) && (
            <Detail
              entry={entry} detail={detail} live={wasRunning} error={error} busy={busy != null} onRetry={load}
              undoNote={note?.at === undoAt ? note : null}
              onUndo={undo}
            />
          )}
        </div>
      </div>
    </Row>
  )
}

export default function Activity({ live, listRef }) {
  const { state, activity, waiting, now } = live
  const title = useRef(null)
  const [older, setOlder] = useState('more')
  const showOlder = async () => {
    setOlder('loading')
    await live.showOlder(ACTIVITY_MOST)
    setOlder('all')
  }
  const showNew = () => {
    live.showNew()
    // The button is gone after this, and the list itself counts as being read.
    title.current?.focus({ preventScroll: true })
  }
  return (
    <section className="mm-section" aria-labelledby="mm-activity-title" data-stg="machine-mcp-activity">
      <div className="mm-head" data-keep="activity">
        <h3 className="stg-list-heading" id="mm-activity-title" ref={title} tabIndex={-1}>Recent activity</h3>
        {waiting > 0 && <button type="button" className="pn-btn pn-btn--compact mm-new" onClick={showNew}>Show {waiting} new</button>}
      </div>
      <p className="pn-detail">Open an edit to see what changed or undo it. Changes made by commands are listed, but cannot be undone here.</p>
      <ul className="mm-list" ref={listRef} aria-labelledby="mm-activity-title">
        {activity.map((entry) => <Entry key={entry.id} entry={entry} now={now} live={live} />)}
        {!activity.length && <li className="mm-empty">{state.enabled ? 'Nothing yet. What assistants do on this computer shows up here.' : 'Nothing yet.'}</li>}
      </ul>
      {activity.length >= ACTIVITY_PAGE && older !== 'all' && (
        <button type="button" className="pn-btn" aria-disabled={older === 'loading' || undefined} onClick={older === 'loading' ? undefined : showOlder}>
          Show older
        </button>
      )}
    </section>
  )
}
