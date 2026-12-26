import { useEffect, useState } from 'react'
import { errorCopy } from '../error-copy.js'
import { hasTauri } from '../pick-folder.js'
import { isMobile } from '../platform.js'
import { Segmented } from '../settings-controls.jsx'
import Toggle from '../Toggle.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import NewChatsStart from './NewChatsStart.jsx'
import Page, { PageNote } from './Page.jsx'
import { useEachVisit, usePageReport, usePrefs, useShell } from './shell.js'

const START_VIEWS = [{ id: 'new', name: 'New chat' }, { id: 'last', name: 'Last view' }]

// The time a fact was read, said plainly. A row the console cannot re-read on
// focus says when it last looked rather than pretending to be live.
const checkedAt = (at) =>
  new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })

export default function Startup() {
  const { web } = useShell()
  const { prefs, setPref, note, setNote } = usePrefs()

  // The Windows startup toggle: the shell's autostart plugin writes the Run
  // key. This one is read once on open and not re-read on focus - the row says
  // when it was read, so a key changed outside the app reads as "older news"
  // rather than as a lie. Toggling re-reads it.
  const [autoStart, setAutoStart] = useState(null)
  const [autoStartAt, setAutoStartAt] = useState(null)
  useEffect(() => {
    if (!hasTauri || isMobile) return
    let cancelled = false
    ;(async () => {
      try {
        const { isEnabled } = await import('@tauri-apps/plugin-autostart')
        const enabled = await isEnabled()
        if (!cancelled) {
          setAutoStart(enabled)
          setAutoStartAt(Date.now())
        }
      } catch {
        /* the row stays absent */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])
  const toggleAutoStart = async () => {
    if (autoStart == null) return
    const wanted = !autoStart
    setNote(null)
    try {
      const { isEnabled, enable, disable } = await import('@tauri-apps/plugin-autostart')
      if (autoStart) await disable()
      else await enable()
      const enabled = await isEnabled()
      setAutoStart(enabled)
      setAutoStartAt(Date.now())
      // Windows can refuse the Run-key write without throwing: the plugin's own
      // read-back then still says what it said before. Say so, or the switch
      // reads as inert and the person cannot tell a locked-down machine from a
      // broken app.
      if (enabled !== wanted) {
        setNote('Launch at login is unchanged: this computer did not let the startup entry change.')
      }
    } catch (err) {
      setNote(errorCopy(err))
    }
  }

  const menus = useAnchoredPicker('settings')
  useEachVisit(() => menus.close())
  usePageReport('startup', { absent: [autoStart == null && 'startup-launch'], busy: menus.anyOpen })

  return (
    <Page
      id="startup"
      title="Startup"
      lead={web || isMobile
        ? 'Choose what opens when you return to RMA, and what new chats start with.'
        : 'Choose what opens, what new chats start with, and whether RMA starts with this computer.'}
    >
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="startup-reopen">
          <div>
            <div className="pn-name">Start with</div>
            <div className="pn-detail">What you see when RMA opens.</div>
          </div>
          <Segmented
            label="Start with"
            value={prefs.startup_view === 'last' ? 'last' : 'new'}
            options={START_VIEWS}
            onChange={(id) => setPref({ startup_view: id })}
          />
        </div>
        <NewChatsStart menus={menus} />
        {autoStart != null && (
          <div className="pn-row" data-stg="startup-launch">
            <div>
              <div className="pn-name">Launch at login</div>
              <div className="pn-detail">
                Starts RMA when you sign in to this computer.
                {autoStartAt ? ` Checked at ${checkedAt(autoStartAt)}.` : ''}
              </div>
            </div>
            <Toggle checked={autoStart} onChange={toggleAutoStart} label="Launch at login" />
          </div>
        )}
        <PageNote>{note}</PageNote>
      </div>
    </Page>
  )
}
