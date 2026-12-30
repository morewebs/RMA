import { useEffect, useRef, useState } from 'react'
import { contextStore } from '../agent-context.js'
import { isDirectMode } from '../integration-mode.js'
import { useConsole } from '../state/console.jsx'
import Toggle from '../Toggle.jsx'
import Page, { PageNote } from './Page.jsx'
import { usePageReport, useShell } from './shell.js'

const ROWS = ['context-tab-notes', 'context-plugin-instructions', 'context-add-servers', 'context-reset']

export default function Context() {
  const { off } = useShell()
  // An RMA from before these choices has no rows for the search to land on.
  const [absent, setAbsent] = useState(false)
  usePageReport('context', { absent: [absent && ROWS] })
  return (
    <Page id="context" title="Context" lead="Choose what RMA adds to chats on this computer.">
      {!off('context') && <Choices onAbsent={setAbsent} />}
    </Page>
  )
}

function Choices({ onAbsent }) {
  const { api, capabilities } = useConsole()
  const [now, setNow] = useState(null)
  const storeRef = useRef(null)
  useEffect(() => {
    const store = contextStore(api, setNow)
    storeRef.current = store
    store.load()
    return () => store.close()
  }, [api])
  const state = now?.state ?? 'loading'
  useEffect(() => {
    if (state !== 'loading') onAbsent(state === 'absent')
  }, [state, onAbsent])

  if (state === 'absent') return <p className="pn-detail">Update RMA on this computer to choose this here.</p>
  if (state === 'failed') {
    return (
      <div className="pn-list">
        <div className="pn-row">
          <div><PageNote>{now.error || 'RMA did not answer.'}</PageNote></div>
          <button type="button" className="pn-btn" onClick={() => storeRef.current.load()}>Try again</button>
        </div>
      </div>
    )
  }
  if (state !== 'ready') return null

  const choice = (key, label) => (
    <Toggle
      checked={now.current[key]}
      onChange={() => storeRef.current.choose(key, !now.current[key])}
      pending={now.saving === key}
      // Its own write leaves it the focus.
      disabled={now.saving !== null && now.saving !== key}
      label={label}
    />
  )
  return (
    <>
      <div className="pn-list">
        <div className="pn-row" data-stg="context-tab-notes">
          <div>
            <div className="pn-name">Open tab notes</div>
            <div className="pn-detail">
              Tells a chat that uses the browser which tabs are open. Off, it keeps its browser tools and any page you share.
            </div>
          </div>
          {choice('tab_notes', 'Open tab notes')}
        </div>
        <div className="pn-row" data-stg="context-plugin-instructions">
          <div>
            <div className="pn-name">Plugin instructions</div>
            <div className="pn-detail">
              Lets your plugins add text when a chat starts, with a message or after a tool. Off, their tools and checks still work.
            </div>
          </div>
          {choice('plugin_instructions', 'Plugin instructions')}
        </div>
        <div className="pn-row" data-stg="context-add-servers">
          <div>
            <div className="pn-name">Add servers</div>
            <div className="pn-detail">
              Lets chats add a server to RMA over SSH when you ask. A chat gets one short hint and reads the rest only then.
            </div>
          </div>
          {choice('add_servers', 'Add servers')}
        </div>
        <div className="pn-row" data-stg="context-reset">
          <div className="pn-detail">
            Changes count from now on. What a chat was already told stays in it.
            {isDirectMode(capabilities) && ' While Apps run without RMA’s tools, RMA adds none of this.'}
          </div>
          <button
            type="button"
            className="pn-btn"
            onClick={() => storeRef.current.reset()}
            disabled={now.saving !== null && now.saving !== 'reset'}
            aria-disabled={now.saving === 'reset' || undefined}
          >
            Reset to default
          </button>
        </div>
      </div>
      <PageNote>{now.error}</PageNote>
    </>
  )
}
