import { useRef, useState } from 'react'
import { errorCopy } from '../../error-copy.js'
import { useConsole } from '../../state/console.jsx'
import { onEscape } from './keep-focus.js'
import { updateFor, updatesLater } from './machine-line.js'
import { cancelUpdate, startUpdate } from './use-machines.js'

const chatsWord = (n) => `${n} ${n === 1 ? 'chat' : 'chats'}`
/** The second tap of a double tap is not an answer to a question it could not have read. */
const READ_MS = 500

function useRun() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const run = async (work) => {
    setBusy(true)
    setError(null)
    try {
      await work()
    } catch (err) {
      setError(errorCopy(err))
    } finally {
      setBusy(false)
    }
  }
  return { busy, error, run }
}

/** Asks only where the update would stop chats. */
function UpdateChoice({ label, working, busy, onChoose }) {
  const [asking, setAsking] = useState(false)
  const askedAt = useRef(0)
  if (!asking || !working) {
    return (
      <button type="button" className="mc-do" disabled={busy} onClick={() => {
        if (!working) { onChoose('now'); return }
        askedAt.current = performance.now()
        setAsking(true)
      }}>{label}</button>
    )
  }
  const choose = (when) => () => {
    if (performance.now() - askedAt.current < READ_MS) return
    setAsking(false)
    onChoose(when)
  }
  return (
    <span className="mc-choice" role="group" aria-label={label} onKeyDown={onEscape(() => setAsking(false))}>
      <button type="button" className="mc-do" autoFocus onClick={choose('idle')}>When {working === 1 ? 'its chat finishes' : 'chats finish'}</button>
      <button type="button" className="mc-do" onClick={choose('now')}>Now, stops {chatsWord(working)}</button>
      <button type="button" className="mc-do is-quiet" onClick={() => setAsking(false)}>Cancel</button>
    </span>
  )
}

/** The update of one machine, on its page. */
export function UpdateAction({ device, entry, chats, refresh, said, onLog }) {
  const { apiFor, thisDevice } = useConsole()
  const { busy, error, run } = useRun()
  const api = apiFor(device.id === thisDevice ? null : device.id)
  const status = entry?.status
  const version = updateFor(device, entry)
  const failed = status?.update?.state === 'failed'
  const waits = device.online && status?.update?.state === 'waiting'
  const asks = chats.filter((row) => row.attention).length
  const go = (to, when) => run(async () => {
    await startUpdate(api, to, when)
    await refresh(device.id)
  })
  return (
    <>
      {version && (
        <UpdateChoice
          label={failed ? 'Try again' : `Update to ${version}`}
          working={chats.length}
          busy={busy}
          onChoose={(when) => go(version, when)}
        />
      )}
      {version && failed && <button type="button" className="mc-do is-quiet" onClick={onLog}>Show log</button>}
      {waits && (
        <span className="mc-choice">
          <button type="button" className="mc-do" disabled={busy} onClick={() => go(status.update.version, 'now')}>
            {chats.length ? `Update now, stops ${chatsWord(chats.length)}` : 'Update now'}
          </button>
          <button type="button" className="mc-do is-quiet" disabled={busy} onClick={() => run(async () => {
            await cancelUpdate(api)
            await refresh(device.id)
          })}>Do not update</button>
        </span>
      )}
      {error && <span className="mc-problem" role="alert">{error}</span>}
      {waits && (said !== 'updating' || asks > 0) && (
        <p className="mc-more">
          {said !== 'updating' && `Updates to ${status.update.version} when its chats finish. `}
          {asks > 0 && (asks === 1 ? 'One of them waits for your answer.' : `${asks} of them wait for your answer.`)}
        </p>
      )}
    </>
  )
}

/** The one line over the list: machines that are behind, and those that will update by themselves. */
export function UpdateAll({ rows, refresh, children = null }) {
  const { apiFor, thisDevice } = useConsole()
  const { busy, error, run } = useRun()
  // One that failed says so in its own row, and is tried again on its own page.
  const behind = rows.map((row) => ({ ...row, version: updateFor(row.device, row.entry) }))
    .filter((row) => row.version && row.entry.status.update?.state !== 'failed')
  const later = rows.filter((row) => updatesLater(row.device, row.entry))
  const versions = [...new Set(behind.map((row) => row.version))]
  const working = behind.reduce((sum, row) => sum + row.chats.length, 0)
  const name = (row) => <span className="pv">{row.device.name}</span>
  return (
    <div className="mc-update">
      {behind.length > 0 && <>
        <span>{behind.length === 1
          ? <>{name(behind[0])} can be updated to {versions[0]}</>
          : <>{behind.length} machines can be updated{versions.length === 1 ? ` to ${versions[0]}` : ''}</>}</span>
        <UpdateChoice
          label={behind.length === 1 ? 'Update' : behind.length === 2 ? 'Update both' : 'Update all'}
          working={working}
          busy={busy}
          onChoose={(when) => run(async () => {
            const failed = (await Promise.allSettled(behind.map(async ({ device, version }) => {
              await startUpdate(apiFor(device.id === thisDevice ? null : device.id), version, when)
              await refresh(device.id)
            }))).find((result) => result.status === 'rejected')
            if (failed) throw failed.reason
          })}
        />
      </>}
      {later.length > 0 && (
        <span role="status">{later.length === 1
          ? <>{name(later[0])} updates when its chats finish</>
          : `${later.length} machines update when their chats finish`}</span>
      )}
      {error && <span className="mc-problem" role="alert">{error}</span>}
      {behind.length === 0 && later.length === 0 && !error && children}
    </div>
  )
}
