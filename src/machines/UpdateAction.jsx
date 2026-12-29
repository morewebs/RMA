import { useCallback, useRef, useState } from 'react'
import { ArrowCircleUp } from '@phosphor-icons/react'
import PickerMenu from '../PickerMenu.jsx'
import { consoleError, errorCopy } from '../error-copy.js'
import { useConsole } from '../state/console.jsx'
import { endsWords, updateFor, updatesLater } from './machine-line.js'
import { Row } from './parts.jsx'
import { cancelUpdate, startUpdate } from './use-machines.js'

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

/** Asks only where the update would stop chats or terminals. */
function UpdateChoice({ label, many = false, chats, terminals, busy, onChoose }) {
  const [asking, setAsking] = useState(false)
  const askedAt = useRef(0)
  const close = useCallback(() => setAsking(false), [])
  const ends = endsWords(chats, terminals)
  const press = () => {
    if (!ends) { onChoose('now'); return }
    askedAt.current = performance.now()
    setAsking((now) => !now)
  }
  return (
    <span className="mc-menu">
      <button type="button" className="dv-act" disabled={busy} data-picker="machine-update" onClick={press}
        {...(ends ? { 'aria-haspopup': 'menu', 'aria-expanded': asking } : {})}>{label}</button>
      {asking && ends && (
        <PickerMenu
          label={label}
          presentation="actions"
          className="mc-choice"
          hideSearch
          align="right"
          items={[
            ...(chats > 0 ? [{
              id: 'idle',
              name: `When ${many ? 'their' : 'its'} ${chats === 1 ? 'chat finishes' : 'chats finish'}${terminals > 0 ? `, stops ${endsWords(0, terminals)}` : ''}`,
            }] : []),
            { id: 'now', name: `Now, stops ${ends}` },
          ]}
          onChoose={(when) => {
            if (performance.now() - askedAt.current < READ_MS) return
            close()
            onChoose(when)
          }}
          onClose={close}
        />
      )}
    </span>
  )
}

/** The update of one machine, as the first row of its page. */
export function UpdateRow({ device, entry, chats, refresh, onLog }) {
  const { apiFor, thisDevice } = useConsole()
  const { busy, error, run } = useRun()
  const api = apiFor(device.id === thisDevice ? null : device.id)
  const status = entry?.status
  const version = updateFor(device, entry)
  const failed = status?.update?.state === 'failed'
  const waits = device.online && status?.update?.state === 'waiting'
  const asks = chats.filter((row) => row.attention).length
  const terminals = status?.terminals ?? 0
  const ends = endsWords(chats.length, terminals)
  const go = (to, when) => run(async () => {
    await startUpdate(api, to, when)
    await refresh(device.id)
  })
  if (!version && !waits) return error ? <p className="mc-problem" role="alert">{error}</p> : null
  const waiting = asks === 0 ? 'When its chats finish' : asks === 1 ? 'When its chats finish. One waits for your answer.' : `When its chats finish. ${asks} wait for your answer.`
  return (
    <Row
      mark={<ArrowCircleUp size={20} />}
      name={`Update to ${waits ? status.update.version : version}`}
      tone={error ? 'bad' : undefined}
      meta={error ? <span role="alert">{error}</span> : waits ? waiting : failed ? 'It did not work last time' : `It runs ${status.release}`}
    >
      {waits ? <>
        <button type="button" className="dv-act" disabled={busy} onClick={() => run(async () => {
          await cancelUpdate(api)
          await refresh(device.id)
        })}>Do not update</button>
        <button type="button" className="dv-act" disabled={busy} onClick={() => go(status.update.version, 'now')}>
          {ends ? `Now, stops ${ends}` : 'Update now'}
        </button>
      </> : <>
        {failed && <button type="button" className="dv-act" onClick={onLog}>Show log</button>}
        <UpdateChoice label={failed ? 'Try again' : 'Update'} chats={chats.length} terminals={terminals} busy={busy} onChoose={(when) => go(version, when)} />
      </>}
    </Row>
  )
}

/** Over the list: machines that are behind, and those that will update by themselves. */
export function UpdateAll({ rows, refresh, children = null }) {
  const { apiFor, thisDevice } = useConsole()
  const { busy, error, run } = useRun()
  // One that failed says so in its own row, and is tried again on its own page.
  const behind = rows.map((row) => ({ ...row, version: updateFor(row.device, row.entry) }))
    .filter((row) => row.version && row.entry.status.update?.state !== 'failed')
  const later = rows.filter((row) => updatesLater(row.device, row.entry))
  const held = later.reduce((sum, row) => sum + row.chats.filter((chat) => chat.attention).length, 0)
  const versions = [...new Set(behind.map((row) => row.version))]
  const working = behind.reduce((sum, row) => sum + row.chats.length, 0)
  const terminals = behind.reduce((sum, row) => sum + (row.entry.status.terminals ?? 0), 0)
  const name = (row) => <span className="pv">{row.device.name}</span>
  return (
    <div className="mc-update">
      {behind.length > 0 && <>
        <span>{behind.length === 1
          ? <>{name(behind[0])} can be updated to {versions[0]}</>
          : <>{behind.length} machines can be updated{versions.length === 1 ? ` to ${versions[0]}` : ''}</>}</span>
        <UpdateChoice
          label={behind.length === 1 ? 'Update' : behind.length === 2 ? 'Update both' : 'Update all'}
          many={behind.length > 1}
          chats={working}
          terminals={terminals}
          busy={busy}
          onChoose={(when) => run(async () => {
            const failed = (await Promise.all(behind.map(async ({ device, version }) => {
              try {
                await startUpdate(apiFor(device.id === thisDevice ? null : device.id), version, when)
                await refresh(device.id)
                return null
              } catch (err) { return `${device.name}: ${errorCopy(err)}` }
            }))).filter(Boolean)
            if (failed.length) throw consoleError(failed.join(' '))
          })}
        />
      </>}
      {later.length > 0 && (
        <span role="status">{later.length === 1
          ? <>{name(later[0])} updates when its chats finish</>
          : `${later.length} machines update when their chats finish`}
          {held > 0 && `. ${held === 1 ? '1 chat waits' : `${held} chats wait`} for your answer`}</span>
      )}
      {error && <span className="mc-problem" role="alert">{error}</span>}
      {behind.length === 0 && later.length === 0 && !error && children}
    </div>
  )
}
