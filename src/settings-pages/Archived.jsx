import { useState } from 'react'
import { deviceName } from '../cloud.js'
import { harnessName } from '../harness-names.js'
import { isMobile } from '../platform.js'
import { chatLabel } from '../bot-names.js'
import { useConsole } from '../state/console.jsx'
import { useDeleteChat } from '../useDeleteChat.jsx'
import Page from './Page.jsx'
import { usePageReport, useShell } from './shell.js'

export default function Archived({ rows, onOpenChat }) {
  const { web } = useShell()
  const { chats, devices, thisDevice, setChatArchived } = useConsole()
  const deletion = useDeleteChat()
  // A profile that refuses storage leaves the archived flag where it was.
  const [archiveRefused, setArchiveRefused] = useState(false)
  const moved = rows.filter((s) => s.moved_to)
  const archived = rows.filter((s) => !s.moved_to)
  usePageReport('archived', { busy: Boolean(deletion.modal) })
  const row = (s) => (
    <div className="pn-row" key={s.id} data-stg={`archived-${s.id}`}>
      <div>
        <div className="pn-name pv">{chatLabel(s, chats[s.id])}</div>
        <div className="pn-detail">
          {harnessName(s.harness)}
          {s.workspace ? <> · <span className="pv">{s.workspace}</span></> : ''}
          {s.moved_to ? <> · Continues on <span className="pv">{s.moved_to.device === thisDevice ? 'this computer' : deviceName(devices, s.moved_to.device)}</span></> : ''}
        </div>
      </div>
      <button type="button" className="pn-btn" onClick={() => onOpenChat(s.id)}>Open</button>
      {!s.nativeArchived && !s.moved_to && (
        <button
          type="button"
          className="pn-btn"
          data-stg="archived-restore-action"
          onClick={() => setArchiveRefused(!setChatArchived(s.id, false))}
        >
          Restore
        </button>
      )}
      {!s.nativeArchived && (
        <button
          type="button"
          className="pn-btn pn-btn--danger"
          data-stg="archived-delete-action"
          title={s.executor ? 'Delete this chat here; other devices delete their copy when they next sync.' : undefined}
          onClick={() => deletion.ask({ ...s, title: chatLabel(s, chats[s.id]) })}
        >
          Delete
        </button>
      )}
    </div>
  )
  return (
    <>
      <Page
        id="archived"
        title="Archived chats"
        lead={`Hidden on this ${web ? 'browser' : isMobile ? 'device' : 'computer'} only. They keep running and syncing. Deleting a synced chat removes it from your other devices too.`}
      >
        {archiveRefused && (
          <p className="stg-note" role="status">
            This computer refused to save that change, so the chat is still archived.
          </p>
        )}
        <div className="pn-list pn-list--tight">
          {archived.length === 0 ? (
            <div className="pn-row">
              <div>
                <div className="pn-name">Nothing archived</div>
                <div className="pn-detail">Archive a chat from the sidebar to tuck it away here.</div>
              </div>
            </div>
          ) : (
            archived.map(row)
          )}
        </div>
        {moved.length > 0 && (
          <>
            <h3 className="pn-section">Moved to another machine</h3>
            <p className="pn-lead">You go on with these where they moved to. Here they are kept to be read, and hidden on all your devices.</p>
            <div className="pn-list pn-list--tight">{moved.map(row)}</div>
          </>
        )}
      </Page>
      {deletion.modal}
    </>
  )
}
