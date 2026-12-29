import { useState } from 'react'
import { errorCopy } from '../../error-copy.js'
import { useConsole } from '../../state/console.jsx'
import { updateFor } from './machine-line.js'
import { cancelUpdate, startUpdate } from './use-machines.js'

const chatsWord = (n) => `${n} ${n === 1 ? 'chat' : 'chats'}`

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
  if (!asking || !working) {
    return <button type="button" className="mc-do" disabled={busy} onClick={() => (working ? setAsking(true) : onChoose('now'))}>{label}</button>
  }
  const choose = (when) => { setAsking(false); onChoose(when) }
  return (
    <span className="mc-choice" role="group" aria-label={label}>
      <button type="button" className="mc-do" autoFocus onClick={() => choose('idle')}>When {working === 1 ? 'its chat finishes' : 'chats finish'}</button>
      <button type="button" className="mc-do" onClick={() => choose('now')}>Now, stops {chatsWord(working)}</button>
      <button type="button" className="mc-do is-quiet" onClick={() => setAsking(false)}>Cancel</button>
    </span>
  )
}

/** The update of one machine, on its page. */
export function UpdateAction({ device, entry, chats, refresh }) {
  const { apiFor, thisDevice } = useConsole()
  const { busy, error, run } = useRun()
  const api = apiFor(device.id === thisDevice ? null : device.id)
  const status = entry?.status
  const version = updateFor(device, entry)
  const waits = device.online && status?.update?.state === 'waiting'
  const go = (to, when) => run(async () => {
    await startUpdate(api, to, when)
    await refresh(device.id)
  })
  return (
    <>
      {version && (
        <UpdateChoice
          label={status.update?.state === 'failed' ? 'Try again' : `Update to ${version}`}
          working={chats.length}
          busy={busy}
          onChoose={(when) => go(version, when)}
        />
      )}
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
    </>
  )
}

/** Every machine that is behind, over the list. `rows` are `{ device, entry, chats }`. */
export function UpdateAll({ rows, refresh }) {
  const { apiFor, thisDevice } = useConsole()
  const { busy, error, run } = useRun()
  const behind = rows.map((row) => ({ ...row, version: updateFor(row.device, row.entry) })).filter((row) => row.version)
  const versions = [...new Set(behind.map((row) => row.version))]
  const working = behind.reduce((sum, row) => sum + row.chats.length, 0)
  const words = behind.length === 1
    ? <><span className="pv">{behind[0].device.name}</span> can be updated to {versions[0]}</>
    : <>{behind.length} machines can be updated{versions.length === 1 ? ` to ${versions[0]}` : ''}</>
  return (
    <div className="mc-unfold" data-open={behind.length > 0 || error ? '' : undefined}>
      <div>
        <p className="mc-update">
          {behind.length > 0 && <><span>{words}</span>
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
            /></>}
          {error && <span className="mc-problem" role="alert">{error}</span>}
        </p>
      </div>
    </div>
  )
}
