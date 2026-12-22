import { useSyncExternalStore } from 'react'
import Toggle from './Toggle.jsx'
import { errorCopy } from './error-copy.js'
import { openExternal } from './platform.js'
import {
  answerUpdates,
  checkForUpdates,
  installUpdate,
  subscribeUpdates,
  updateState,
} from './updates.js'

// Settings > This install: is there a newer RMA, and should the app
// keep looking. Installing always waits for the user's click: the app stops
// its daemon and restarts into the new version, so it never happens under
// them.

// Where a build without the updater sends people for a new version.
const RELEASE_PAGE = 'https://github.com/morewebs/RMA/releases/latest'

export default function UpdatesRow() {
  const s = useSyncExternalStore(subscribeUpdates, updateState)
  const auto = s.consent === true
  const status = s.installing
    ? "Installing. The app restarts when it's done."
    : s.checking
      ? 'Looking for a newer version…'
      : !s.enabled
        ? "This build can't update itself. Download new versions from the release page on GitHub."
        : s.available
          ? `Version ${s.available.version} is ready. Your chats stop while the app restarts.`
          : s.error
            ? errorCopy(s.error)
            : s.checkedAt
              ? 'This is the newest version.'
              : auto
                ? 'Looks on launch and every 6 hours while the app runs.'
                : 'Not checked yet. Press Check now.'
  return (
    <>
      <div className="pn-row" data-stg="install-updates">
        <div>
          <div className="pn-name">Updates</div>
          <div className="pn-detail">{status}</div>
        </div>
        {!s.enabled ? (
          <button
            type="button"
            className="pn-btn"
            onClick={() => openExternal(RELEASE_PAGE).catch(() => {})}
          >
            Open release page
          </button>
        ) : s.available ? (
          <button type="button" className="pn-btn" onClick={installUpdate} disabled={s.installing}>
            Update and restart
          </button>
        ) : (
          <button type="button" className="pn-btn" onClick={() => checkForUpdates()} disabled={s.checking || s.installing}>
            Check now
          </button>
        )}
      </div>
      {/* A build that cannot update itself has nothing to look for. */}
      {s.enabled && (
      <div className="pn-row" data-stg="install-updates-auto">
        <div>
          <div className="pn-name">Tell me when a new version is out</div>
          <div className="pn-detail">RMA asks GitHub for the newest release every 6 hours. Nothing about you is sent.</div>
        </div>
        <Toggle
          checked={auto}
          label="Tell me when a new version is out"
          onChange={() => answerUpdates(!auto)}
        />
      </div>
      )}
    </>
  )
}
