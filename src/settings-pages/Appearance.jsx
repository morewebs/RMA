import AppearanceSetting from '../AppearanceSetting.jsx'
import { useAppLock } from '../phone/app-lock.js'
import { applyAppearance, applyDensity, applyPrivacyMode, applyReduceMotion } from '../settings.js'
import { Segmented } from '../settings-controls.jsx'
import Toggle from '../Toggle.jsx'
import Page, { PageNote } from './Page.jsx'
import { useFocusTick, usePageReport, usePrefs } from './shell.js'

const DENSITIES = [{ id: 'comfortable', name: 'Comfortable' }, { id: 'compact', name: 'Compact' }]

/** `extra` is what the web console adds below: its push notifications. */
export default function Appearance({ extra = null }) {
  const { prefs, setPref, note } = usePrefs()
  // The phone's own code can be set or removed while RMA is in the background.
  const { lock, pending, change } = useAppLock(useFocusTick())
  usePageReport('appearance', { absent: [!lock && 'appearance-lock'] })

  // The document attribute follows the stored preference, never ahead of it: a
  // switch that reads on while the app is not is worse than one that stayed
  // off, and a failed save has to leave both of them where they were.
  const toggleReduce = () => {
    const value = !prefs.reduce_motion
    if (!setPref({ reduce_motion: value })) return
    applyReduceMotion(document, value)
  }

  const togglePrivacy = () => {
    const value = !prefs.privacy_mode
    if (!setPref({ privacy_mode: value })) return
    applyPrivacyMode(document, value)
  }

  return (
    <Page id="appearance" title="Appearance" lead="How RMA looks on this device.">
      <div className="pn-list pn-list--tight">
        <AppearanceSetting value={prefs.appearance} onChange={(appearance) => {
          if (setPref({ appearance })) applyAppearance(document, appearance)
        }} />
        <div className="pn-row" data-stg="appearance-density">
          <div>
            <div className="pn-name">Density</div>
            <div className="pn-detail">
              How close rows sit in the sidebar, Board, Machines, Teams and lists. Chats keep their spacing.
            </div>
          </div>
          <Segmented
            label="Density"
            value={prefs.density === 'compact' ? 'compact' : 'comfortable'}
            options={DENSITIES}
            onChange={(value) => {
              // The same rule as the two toggles below: the document
              // follows a preference that was actually kept.
              if (!setPref({ density: value })) return
              applyDensity(document, value)
            }}
          />
        </div>
        <div className="pn-row" data-stg="appearance-motion">
          <div>
            <div className="pn-name">Reduce motion</div>
            <div className="pn-detail">Turns off decorative motion and picker transitions.</div>
          </div>
          <Toggle checked={prefs.reduce_motion} onChange={toggleReduce} label="Reduce motion" />
        </div>
        {lock && (
          <div className="pn-row" data-stg="appearance-lock">
            <div>
              <div className="pn-name">App lock</div>
              <div className="pn-detail">
                {lock.available || lock.on
                  ? 'Asks for your fingerprint, face or screen lock when you open RMA, and after a minute away. Recent apps does not show what was open.'
                  : 'Set a screen lock in Android settings first.'}
              </div>
            </div>
            <Toggle checked={lock.on} onChange={change} pending={pending} disabled={!lock.available && !lock.on} label="App lock" />
          </div>
        )}
        <div className="pn-row" data-stg="appearance-privacy">
          <div>
            <div className="pn-name">Privacy mode</div>
            <div className="pn-detail">
              For recordings and streams: blurs chat titles, projects, paths, device names, your
              email and the transcript. What you type stays readable.
            </div>
          </div>
          <Toggle checked={prefs.privacy_mode} onChange={togglePrivacy} label="Privacy mode" />
        </div>
      </div>
      <PageNote>{note}</PageNote>
      {extra}
    </Page>
  )
}
