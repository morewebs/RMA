import { lazy, Suspense, useState, useSyncExternalStore } from 'react'
import { CircleNotch } from '@phosphor-icons/react'
import { version } from '../../package.json'
import AboutModal from '../AboutModal.jsx'
import { githubAndroidUpdates, playAndroidUpdates } from '../android-updates.js'
import { hasTauri } from '../pick-folder.js'
import { isMobile } from '../platform.js'
import PlayStoreUpdateButton from '../PlayStoreUpdateButton.jsx'
import { SplashMark } from '../Splash.jsx'
import { useConsole } from '../state/console.jsx'
import { subscribeUpdates, updateState } from '../updates.js'
import UpdatesRow from '../UpdatesRow.jsx'
import Page from './Page.jsx'
import { usePageReport, useShell } from './shell.js'

const distribution = import.meta.env.VITE_ANDROID_DISTRIBUTION
const playUpdates = distribution === 'play' && playAndroidUpdates({
  native: hasTauri,
  mobile: isMobile,
  distribution,
})
const AndroidUpdateBadge = (distribution === 'github' || distribution === 'github-nightly')
  ? lazy(() => import('../AndroidUpdateBadge.jsx'))
  : null
const githubUpdates = Boolean(AndroidUpdateBadge) && githubAndroidUpdates({
  native: hasTauri,
  mobile: isMobile,
  distribution,
})

export default function About({ onReplay }) {
  const { web } = useShell()
  const { api, capabilities } = useConsole()
  const updates = useSyncExternalStore(subscribeUpdates, updateState)
  const [about, setAbout] = useState(false)
  usePageReport('this-install', {
    absent: [
      !hasTauri && ['install-updates', 'install-updates-auto'],
      // A build that cannot update itself hides the automatic-look row.
      !updates.enabled && 'install-updates-auto',
      !playUpdates && 'install-updates-play',
      !onReplay && 'install-first-run',
    ],
    busy: about,
  })
  return (
    <>
      <Page id="this-install" title="About">
        <div className="pn-list pn-list--tight">
          <div className="pn-row stg-identity" data-stg="install-version">
            <SplashMark className="stg-identity-mark" />
            <div>
              <div className="pn-name">RMA</div>
              <div className="pn-detail">Version {version}, background service {capabilities?.daemon ?? 'not connected'}</div>
            </div>
            <button type="button" className="pn-btn" onClick={() => setAbout(true)}>Licenses</button>
          </div>
          {playUpdates && (
            <div className="pn-row" data-stg="install-updates-play">
              <div>
                <div className="pn-name">Updates</div>
                <div className="pn-detail">Google Play handles updates for this build.</div>
              </div>
              <PlayStoreUpdateButton className="pn-btn" />
            </div>
          )}
          {githubUpdates && AndroidUpdateBadge && (
            <div className="pn-row" data-stg="install-updates-android">
              <div>
                <div className="pn-name">Updates</div>
                <div className="pn-detail">Check GitHub releases for a newer Android build.</div>
              </div>
              <Suspense fallback={<span className="pn-state" role="status"><CircleNotch size={14} aria-hidden="true" /> Checking…</span>}>
                <AndroidUpdateBadge version={version} />
              </Suspense>
            </div>
          )}
          {!isMobile && hasTauri && <UpdatesRow />}
          {!web && !isMobile && onReplay && (
            <div className="pn-row" data-stg="install-first-run">
              <div>
                <div className="pn-name">First-run steps</div>
                <div className="pn-detail">Shows them again. The chats stay.</div>
              </div>
              <button type="button" className="pn-btn" onClick={onReplay}>Show</button>
            </div>
          )}
        </div>
      </Page>
      {about && (
        <AboutModal
          initialView="licenses"
          onClose={() => setAbout(false)}
          daemonVersion={capabilities?.daemon ?? null}
          api={api}
        />
      )}
    </>
  )
}
