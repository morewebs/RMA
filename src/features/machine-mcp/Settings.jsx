import { useCallback, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useConsole } from '../../state/console.jsx'
import { useCloudSignIn } from '../../use-cloud-sign-in.js'
import { useAnchoredPicker } from '../../use-anchored-picker.js'
import { useArmedRow } from '../../use-armed-row.js'
import { armRow, clearRow, rowIsArmed } from '../../row-confirm.js'
import CloudSignInLink from '../../CloudSignInLink.jsx'
import FolderPickerModal from '../../FolderPickerModal.jsx'
import PickerMenu from '../../PickerMenu.jsx'
import Toggle from '../../Toggle.jsx'
import Activity from './Activity.jsx'
import AllowDialog from './AllowDialog.jsx'
import LinkSetup from './LinkSetup.jsx'
import Row from './Row.jsx'
import { useMachineMcp } from './use-machine-mcp.js'
import { ACCESS, agentsProblem, connectionNotice, taskStatus, when } from './view.js'
import './machine-mcp.css'

function Note({ note, at }) {
  const mine = note?.at === at ? note : null
  return <p className="mm-note" data-bad={mine?.bad ? '' : undefined} role="status">{mine?.text}</p>
}

/** A button that asks once more before it acts, without changing width. */
function Confirmed({ id, label, sure, pending, busy, armed, watch, onArm, onConfirm }) {
  if (!rowIsArmed(armed, id)) {
    return <button type="button" className="pn-btn mm-two" onClick={() => onArm(id)} aria-disabled={busy || undefined}>{pending ? 'Working…' : label}</button>
  }
  return (
    <button type="button" className="pn-btn pn-btn--danger mm-two" ref={watch.buttonRef} onBlur={watch.onBlur} onClick={onConfirm}>
      {sure}
    </button>
  )
}

function Connection({ notice, signIn, busy, settled, onAllow, onCreate }) {
  // One that appears while the page is being looked at opens its space gently.
  const [fresh] = useState(() => settled.current)
  const alert = notice.need === 'sign-in' ? signIn.alertFor(notice.text) : null
  return (
    <div className="mm-notice" data-fresh={fresh || undefined}><div className="mm-fold"><div className="mm-connection">
      <p>{notice.text}</p>
      {notice.need === 'sign-in' && (signIn.signingIn
        ? <button type="button" className="pn-btn" onClick={signIn.cancel}>Cancel sign-in</button>
        : <button type="button" className="pn-btn mm-primary" onClick={signIn.start} disabled={!signIn.ready} aria-disabled={signIn.busy || undefined}>{signIn.again ? 'Sign in again' : 'Sign in'}</button>)}
      {notice.need === 'allow' && <button type="button" className="pn-btn mm-primary" onClick={onAllow}>Review and allow</button>}
      {notice.need === 'link' && <button type="button" className="pn-btn mm-primary" onClick={onCreate} aria-disabled={busy || undefined}>{notice.action}</button>}
      {alert && <p className="mm-note" data-bad="" role="alert">{alert}</p>}
      {signIn.link && <div className="mm-sign-in"><CloudSignInLink key={signIn.link} link={signIn.link} inRow /></div>}
    </div></div></div>
  )
}

function MachineMcp() {
  const { api, cloud } = useConsole()
  const signIn = useCloudSignIn()
  const root = useRef(null)
  const activity = useRef(null)
  const live = useMachineMcp(api, root, activity)
  const { state, tasks, now, busy, note, error, act } = live
  const menus = useAnchoredPicker('machine-mcp')
  const [asking, setAsking] = useState(false)
  const closeAsking = useCallback(() => setAsking(false), [])
  const [picking, setPicking] = useState(false)
  const [armed, setArmed] = useState(null)
  const watch = useArmedRow(armed, setArmed)

  const on = state?.enabled === true
  const notice = state ? connectionNotice(state, cloud) : null
  const access = ACCESS.find(({ id }) => id === state?.access)
  const running = tasks.filter((task) => task.running)
  const confirm = { armed, watch, busy: busy != null, onArm: (id) => setArmed((current) => armRow(current, id)) }
  const sure = (...args) => { setArmed(clearRow()); void act(...args) }

  const turnOn = async () => {
    if (state.cloud.privacyMode === 'e2ee') { setAsking(true); return }
    const failure = await act('switch', 'switch', (client) => client.turnOn(false))
    if (failure?.code === 'cloud_features_required') { live.clearNote(); setAsking(true) }
  }
  const flip = () => {
    if (on) void act('switch', 'switch', (client) => client.turnOff(), 'Off. Assistants can no longer reach this computer, and their commands were stopped.')
    else void turnOn()
  }
  const switchNote = busy === 'switch' ? (on ? 'Turning off…' : 'Setting up your link…')
    : note?.at === 'switch' ? note.text
      : error ? (state ? `${error} This page shows what was last known.` : error)
        : !state ? (api?.ready ? 'Loading…' : 'Waiting for the RMA service on this computer.') : null

  return (
    <div className="mm-page" ref={root}>
      <p className="pn-lead mm-lead">
        Let an assistant you already use, like Claude’s free chat, work on this computer: read and edit files, run commands. You copy one link, and nothing else needs installing.
      </p>

      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="machine-mcp-on" data-keep="switch">
          <div>
            <div className="pn-name">Let assistants work on this computer</div>
            <div className="pn-detail">Commands can do anything your own account here can do. The computer has to be on, with RMA open.</div>
          </div>
          <Toggle
            label="Let assistants work on this computer" checked={on} onChange={flip} pending={busy != null}
            disabled={!state || (!on && (notice != null))}
          />
        </div>
      </div>
      <p className="mm-note mm-switch-note" data-bad={(busy !== 'switch' && (note?.at === 'switch' ? note.bad : error)) ? '' : undefined} role="status">{switchNote}</p>
      {error && !state && <button type="button" className="pn-btn" onClick={() => live.refresh()}>Try again</button>}

      {notice && (
        <Connection
          notice={notice} signIn={signIn} busy={busy != null} settled={live.settled} onAllow={() => setAsking(true)} onCreate={turnOn}
        />
      )}

      {on && state.link && <LinkSetup key={state.link} link={state.link} computer={state.computer} />}

      {on && (
        <>
          <section className="mm-section" aria-labelledby="mm-limits-title">
            <h3 className="stg-list-heading" id="mm-limits-title" data-keep="limits">What assistants may do</h3>
            <div className="pn-list pn-list--tight">
              <div className="pn-row" data-keep="access">
                <div>
                  <div className="pn-name">Access</div>
                  <div className="pn-detail">{access.detail}</div>
                </div>
                <button type="button" className="pn-btn" aria-label={`Access: ${access.name}`} {...menus.trigger('access')}>{access.name}</button>
                {menus.isOpen('access') && (
                  <PickerMenu
                    label="Access" hideSearch wide items={ACCESS} groups={null} selectedId={state.access}
                    onChoose={(id) => {
                      menus.close()
                      if (id !== state.access) void act('access', 'limits', (client) => client.change({ access: id }), state.access === 'full' ? 'Saved. Commands that were running were stopped.' : 'Saved.')
                    }}
                    {...menus.menu}
                  />
                )}
              </div>
              <div className="pn-row" data-keep="folder">
                <div>
                  <div className="pn-name">Start folder</div>
                  <div className="pn-detail">Where assistants begin. They can still open other folders.</div>
                  <div className="mm-path pv">{state.startIn ?? state.defaultStartIn}</div>
                </div>
                <div className="pn-actions">
                  {state.startIn && (
                    <button type="button" className="pn-btn" aria-disabled={busy != null || undefined} onClick={() => act('folder', 'limits', (client) => client.change({ start_in: null }), 'Start folder reset.')}>Reset</button>
                  )}
                  <button type="button" className="pn-btn" aria-haspopup="dialog" onClick={() => setPicking(true)}>Choose</button>
                </div>
              </div>
            </div>
            <Note note={note} at="limits" />
          </section>

          <section className="mm-section" aria-labelledby="mm-agents-title">
            <h3 className="stg-list-heading" id="mm-agents-title" data-keep="agents">Connected assistants</h3>
            <ul className="mm-list">
              {state.agents.map((agent) => (
                <Row className="mm-item" key={agent.id} keep={`agent-${agent.id}`} settled={live.settled}>
                  <div className="mm-item-row">
                    <div>
                      <div className="pn-name pv">{agent.name}</div>
                      <div className="pn-detail">{agent.lastSeen ? `Last used ${when(agent.lastSeen, now)}` : 'Not used yet'}</div>
                    </div>
                    <Confirmed
                      {...confirm} id={`agent-${agent.id}`} label="Disconnect" sure="Disconnect it" pending={busy === `agent-${agent.id}`}
                      onConfirm={() => sure(`agent-${agent.id}`, 'agents', (client) => client.disconnect(agent.id), 'Disconnected. It has to sign in again to come back.')}
                    />
                  </div>
                </Row>
              ))}
              {!state.agents.length && <li className="mm-empty">{state.agentsError ? agentsProblem(state.agentsError) : 'None yet. An assistant shows up here once it has signed in.'}</li>}
            </ul>
            <p className="mm-note" data-bad={note?.at === 'agents' && note.bad ? '' : undefined} role="status">
              {note?.at === 'agents' ? note.text : state.agentsError && state.agents.length ? agentsProblem(state.agentsError) : null}
            </p>
          </section>

          <section className="mm-section" aria-labelledby="mm-tasks-title">
            <div className="mm-head" data-keep="tasks">
              <h3 className="stg-list-heading" id="mm-tasks-title">Running commands</h3>
              <button
                type="button" className="pn-btn pn-btn--compact" disabled={!running.length} aria-disabled={busy != null || undefined}
                onClick={() => act('stop-all', 'tasks', (client) => client.stopAll(), 'Everything was stopped.')}
              >
                Stop all
              </button>
            </div>
            <ul className="mm-list">
              {tasks.map((task) => (
                <Row className="mm-item" key={task.id} keep={`task-${task.id}`} settled={live.settled}>
                  <div className="mm-item-row">
                    <div>
                      <code className="mm-command pv">{task.command}</code>
                      <div className="mm-meta">
                        <span className="pv">{task.agent}</span><span>{taskStatus(task, now)}</span><span className="pv">{task.cwd}</span>
                      </div>
                    </div>
                    <button
                      type="button" className="pn-btn mm-stop" disabled={!task.running} aria-disabled={busy != null || undefined} aria-label={`Stop ${task.command}`}
                      onClick={() => act(`task-${task.id}`, 'tasks', (client) => client.stop(task.id))}
                    >
                      {busy === `task-${task.id}` ? 'Stopping…' : task.running ? 'Stop' : 'Ended'}
                    </button>
                  </div>
                </Row>
              ))}
              {!tasks.length && <li className="mm-empty">Nothing is running.</li>}
            </ul>
            <Note note={note} at="tasks" />
          </section>
        </>
      )}

      {state && (on || live.activity.length > 0) && <Activity live={live} listRef={activity} />}

      {on && state.link && (
        <section className="mm-section">
          <div className="pn-list pn-list--tight">
            <div className="pn-row" data-keep="new-link">
              <div>
                <div className="pn-name">New link</div>
                <div className="pn-detail">The old link stops at once, and every assistant needs the new one.</div>
              </div>
              <Confirmed
                {...confirm} id="new-link" label="New link" sure="Replace it" pending={busy === 'new-link'}
                onConfirm={() => sure('new-link', 'new-link', (client) => client.newLink(), 'The new link is at the top of this page. The old one no longer works.')}
              />
            </div>
          </div>
          <Note note={note} at="new-link" />
        </section>
      )}

      {asking && <AllowDialog onClose={closeAsking} onAllow={() => act('switch', null, (client) => client.turnOn(true))} />}
      {picking && createPortal(
        <FolderPickerModal
          api={api} where="this computer" start={state?.startIn ?? state?.defaultStartIn}
          onClose={() => setPicking(false)}
          onChoose={(path) => {
            setPicking(false)
            void act('folder', 'limits', (client) => client.change({ start_in: path }), 'Start folder saved.')
          }}
        />, document.body,
      )}
    </div>
  )
}

export default { 'machine-mcp': MachineMcp }
