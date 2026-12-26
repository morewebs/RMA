import { useEffect, useState } from 'react'
import { errorCopy } from '../error-copy.js'
import { hasTauri } from '../pick-folder.js'
import Toggle from '../Toggle.jsx'
import Page, { PageNote } from './Page.jsx'
import { useEachVisit, useFocusTick, usePageReport } from './shell.js'

export default function Window() {
  const focusTick = useFocusTick()
  // The one line for a change the shell refused.
  const [note, setNote] = useState(null)
  useEachVisit(() => setNote(null))

  // Keeping RMA in the tray when the window closes: the shell's own
  // setting (on by default when this computer is a machine). Absent where no
  // tray can be shown. Re-asked on focus, because the close behaviour can
  // change it while Settings sits open behind another window.
  const [tray, setTray] = useState(null)
  useEffect(() => {
    if (!hasTauri) return
    let cancelled = false
    ;(async () => {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const view = await invoke('tray_prefs')
        if (!cancelled) setTray(view)
      } catch {
        /* the row stays absent, or keeps the value it had */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [focusTick])
  const toggleTray = async () => {
    if (!tray) return
    const wanted = !tray.keep_running
    setNote(null)
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      const next = await invoke('set_tray_prefs', { keepRunning: wanted })
      setTray(next)
      // The shell answers with the setting it holds. One that comes back the
      // other way round means the change did not take, and the row must not
      // look as though it did.
      if (next && typeof next.keep_running === 'boolean' && next.keep_running !== wanted) {
        setNote('Keep running in the tray is unchanged: RMA could not change this setting.')
      }
    } catch (err) {
      setNote(errorCopy(err))
    }
  }

  // The window's z-order: the shell's own setting, off until the person turns
  // it on. The shell writes the flag at launch and at every change, so this
  // row is the whole of the choice.
  const [above, setAbove] = useState(null)
  useEffect(() => {
    if (!hasTauri) return
    let cancelled = false
    ;(async () => {
      try {
        const { invoke } = await import('@tauri-apps/api/core')
        const view = await invoke('window_prefs')
        if (!cancelled) setAbove(view)
      } catch {
        /* the row stays absent, or keeps the value it had */
      }
    })()
    return () => {
      cancelled = true
    }
  }, [])
  const toggleAbove = async () => {
    if (!above) return
    const wanted = !above.keep_above
    setNote(null)
    try {
      const { invoke } = await import('@tauri-apps/api/core')
      const next = await invoke('set_window_prefs', { keepAbove: wanted })
      setAbove(next)
      // The shell answers with the setting it holds. One that comes back the
      // other way round means the change did not take, and the row must not
      // look as though it did.
      if (next && typeof next.keep_above === 'boolean' && next.keep_above !== wanted) {
        setNote('Keep above other windows is unchanged: RMA could not change this setting.')
      }
    } catch (err) {
      setNote(errorCopy(err))
    }
  }

  // Nothing to set here, so no title over nothing.
  const none = !tray?.available && !above
  usePageReport('window', { absent: [none && 'window', !tray?.available && 'startup-tray', !above && 'startup-above'] })

  return (
    <Page id="window" title="Window" lead="What closing the window does, and whether it stays in front." hidden={none}>
      {!none && (
        <div className="pn-list pn-list--tight">
          {tray?.available && (
            <div className="pn-row" data-stg="startup-tray">
              <div>
                <div className="pn-name">Keep running in the tray</div>
                <div className="pn-detail">
                  {tray.machine
                    ? 'Closing the window leaves RMA running, so your other devices can still reach this one. Quit from the tray icon.'
                    : 'Closing the window leaves RMA running, so chats here keep going. Quit from the tray icon.'}
                </div>
              </div>
              <Toggle
                checked={tray.keep_running}
                onChange={toggleTray}
                label="Keep running in the tray"
              />
            </div>
          )}
          {above && (
            <div className="pn-row" data-stg="startup-above">
              <div>
                <div className="pn-name">Keep above other windows</div>
                <div className="pn-detail">
                  The window stays in front of other apps while RMA is open.
                </div>
              </div>
              <Toggle
                checked={above.keep_above}
                onChange={toggleAbove}
                label="Keep above other windows"
              />
            </div>
          )}
        </div>
      )}
      <PageNote>{note}</PageNote>
    </Page>
  )
}
