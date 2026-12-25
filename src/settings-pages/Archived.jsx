import { useState } from 'react'
import DeleteChatModal from '../DeleteChatModal.jsx'
import { harnessName } from '../harness-names.js'
import { isMobile } from '../platform.js'
import { chatTitle } from '../shape.js'
import { useConsole } from '../state/console.jsx'
import Page from './Page.jsx'
import { usePageReport, useShell } from './shell.js'

export default function Archived({ rows, onOpenChat }) {
  const { web } = useShell()
  const { chats, setChatArchived, deleteChat } = useConsole()
  const [deleting, setDeleting] = useState(null)
  // A profile that refuses storage leaves the archived flag where it was.
  const [archiveRefused, setArchiveRefused] = useState(false)
  usePageReport('archived', { busy: Boolean(deleting) })
  return (
    <>
      <Page
        id="archived"
        title="Archived chats"
        lead={`Hidden on this ${web ? 'browser' : isMobile ? 'device' : 'computer'} only. They keep running and syncing. Deleting a synced chat removes it from your other devices too.`}
        machine
      >
        {archiveRefused && (
          <p className="stg-note" role="status">
            This computer refused to save that change, so the chat is still archived.
          </p>
        )}
        <div className="pn-list pn-list--tight">
          {rows.length === 0 ? (
            <div className="pn-row">
              <div>
                <div className="pn-name">Nothing archived</div>
                <div className="pn-detail">Archive a chat from the sidebar to tuck it away here.</div>
              </div>
            </div>
          ) : (
            rows.map((s) => (
              <div className="pn-row" key={s.id} data-stg={`archived-${s.id}`}>
                <div>
                  <div className="pn-name pv">{chatTitle({ title: chats[s.id]?.title ?? s.title })}</div>
                  <div className="pn-detail">
                    {harnessName(s.harness)}
                    {s.workspace ? <> · <span className="pv">{s.workspace}</span></> : ''}
                  </div>
                </div>
                <button type="button" className="pn-btn" onClick={() => onOpenChat(s.id)}>Open</button>
                {!s.nativeArchived && (
                  <button
                    type="button"
                    className="pn-btn"
                    data-stg="archived-restore-action"
                    onClick={() => setArchiveRefused(!setChatArchived(s.id, false))}
                  >
                    Restore
                  </button>
                )}
                {s.executor && (
                  <button
                    type="button"
                    className="pn-btn pn-btn--danger"
                    data-stg="archived-delete-action"
                    title="Delete this chat here; other devices delete their copy when they next sync."
                    onClick={() => setDeleting(s)}
                  >
                    Delete
                  </button>
                )}
              </div>
            ))
          )}
        </div>
      </Page>
      {deleting && (
        <DeleteChatModal
          title={chats[deleting.id]?.title ?? deleting.title ?? 'This chat'}
          onClose={() => setDeleting(null)}
          onDelete={() => deleteChat(deleting.id)}
        />
      )}
    </>
  )
}
