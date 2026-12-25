import { useEffect, useState, useSyncExternalStore } from 'react'
import { call as callShell, clearHistory, getState as getBrowserState, removeBookmark, subscribe as subscribeBrowser } from '../browser-store.js'
import BrowserClearData from '../BrowserClearData.jsx'
import { errorCopy } from '../error-copy.js'
import { hasTauri } from '../pick-folder.js'
import { armRow, clearRow, rowIsArmed } from '../row-confirm.js'
import Page from './Page.jsx'
import { useEachVisit, usePageReport } from './shell.js'

export default function BrowserData() {
  // The browser's store already holds the bookmarks, the reading record and the
  // download ledger on this computer, so the page reads that store rather than
  // a second copy. The armed row is the same rule as the project's (one press to ask, one to
  // act), and the note carries the store's own words when an action finishes.
  const browserStore = useSyncExternalStore(subscribeBrowser, getBrowserState)
  const [armedBrowser, setArmedBrowser] = useState(null)
  const [browserNote, setBrowserNote] = useState(null)
  useEachVisit(() => setArmedBrowser(clearRow()))
  // Whether this build's shell can clear the whole profile's data (Windows
  // today: it answers `clear_site`).
  const [profileClearable, setProfileClearable] = useState(false)
  const [clearingData, setClearingData] = useState(false)
  useEffect(() => {
    if (!hasTauri) return undefined
    let live = true
    callShell('browser_features').then((features) => {
      if (live) setProfileClearable(Boolean(features?.clear_site))
    })
    return () => {
      live = false
    }
  }, [])
  const bookmarkCount = browserStore.bookmarks.length
  const historyCount = browserStore.history.length
  const downloadCount = (browserStore.downloads ?? []).length
  const lastDownload = (browserStore.downloads ?? []).find((d) => d.path) ?? null
  // Clearing reads the store's own functions: the reading record has one
  // clear (its own), and a bookmark is removed by the same call the bar's
  // editor uses, so neither rule is restated here.
  const clearTheHistory = () => {
    setArmedBrowser(clearRow())
    // This window's record goes at once; the daemon's (which ranks the new
    // tab page's shortcuts) with it, and a refusal is said.
    clearHistory()
      .then(() => setBrowserNote('History cleared.'))
      .catch((err) => setBrowserNote(errorCopy(err)))
  }
  const clearTheBookmarks = () => {
    for (const mark of getBrowserState().bookmarks) removeBookmark(mark.id)
    setArmedBrowser(clearRow())
    setBrowserNote('Bookmarks cleared.')
  }
  // The shell's own call, the one the pane's download row makes: it reveals a
  // downloaded file in its folder. A download is not cleared from here, so the
  // row only shows the newest one where it already is.
  const showLastDownload = () => {
    if (!lastDownload) return
    callShell('browser_reveal', { path: lastDownload.path })
  }

  usePageReport('browser-data', { absent: [!profileClearable && 'browser-clear-data'] })

  return (
    <Page
      id="browser-data"
      title="Data & downloads"
      lead="What the built-in browser keeps on this computer. With Cloud on, bookmarks follow your account; the rest stays here."
    >
      <div className="pn-list pn-list--tight">
        <div className="pn-row" data-stg="browser-bookmarks">
          <div>
            <div className="pn-name">Bookmarks</div>
            <div className="pn-detail">
              {bookmarkCount} kept. With this computer in Cloud they follow your
              account to your other devices.
            </div>
          </div>
          <span data-stg="browser-bookmarks-clear">
          {rowIsArmed(armedBrowser, 'browser-bookmarks-clear') ? (
            <button
              type="button"
              className="pn-btn pn-btn--danger"
              onClick={clearTheBookmarks}
              onBlur={() => setArmedBrowser(clearRow())}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault()
                  setArmedBrowser(clearRow())
                }
              }}
            >
              Clear them
            </button>
          ) : (
            <button
              type="button"
              className="pn-btn"
              disabled={bookmarkCount === 0}
              title={bookmarkCount === 0 ? 'Nothing is kept yet.' : undefined}
              onClick={() => setArmedBrowser((current) => armRow(current, 'browser-bookmarks-clear'))}
            >
              Clear bookmarks
            </button>
          )}
          </span>
        </div>
        <div className="pn-row" data-stg="browser-history">
          <div>
            <div className="pn-name">History</div>
            <div className="pn-detail">
              {historyCount} {historyCount === 1 ? 'page' : 'pages'} in history, on this computer
              only. A private tab is never recorded.
            </div>
          </div>
          <span data-stg="browser-history-clear">
          {rowIsArmed(armedBrowser, 'browser-history-clear') ? (
            <button
              type="button"
              className="pn-btn pn-btn--danger"
              onClick={clearTheHistory}
              onBlur={() => setArmedBrowser(clearRow())}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault()
                  setArmedBrowser(clearRow())
                }
              }}
            >
              Clear it
            </button>
          ) : (
            <button
              type="button"
              className="pn-btn"
              disabled={historyCount === 0}
              title={historyCount === 0 ? 'Nothing has been read in this window yet.' : undefined}
              onClick={() => setArmedBrowser((current) => armRow(current, 'browser-history-clear'))}
            >
              Clear history
            </button>
          )}
          </span>
        </div>
        <div className="pn-row" data-stg="browser-profile">
          <div>
            <div className="pn-name">Cookies and site data</div>
            {/* No button: the shell clears site data for the tab you are
                on, so this is a fact about where it lives rather than an
                action that would do nothing from here. */}
            <div className="pn-detail">
              Shared by every tab on this computer. Clear one site from the
              browser's own menu{profileClearable ? ', or every site with Clear browsing data below' : ''}.
            </div>
          </div>
        </div>
        <div className="pn-row" data-stg="browser-downloads">
          <div>
            <div className="pn-name">Downloads</div>
            <div className="pn-detail">
              {downloadCount} file{downloadCount === 1 ? '' : 's'} the tabs saved, in your
              Downloads folder. The browser lists them on its own Downloads page.
            </div>
          </div>
          <span data-stg="browser-downloads-open">
          <button
            type="button"
            className="pn-btn"
            disabled={!lastDownload}
            title={lastDownload ? lastDownload.path : 'No download has finished yet.'}
            onClick={showLastDownload}
          >
            Show the last one
          </button>
          </span>
        </div>
        {/* Every site at once: the shell clears the shared profile
            whole, so this shows only where the shell says it can. */}
        {profileClearable && (
          <div className="pn-row" data-stg="browser-clear-data">
            <div>
              <div className="pn-name">Clear browsing data</div>
              <div className="pn-detail">
                History over a time range, and every site's cookies, site data and cached files.
              </div>
            </div>
            <button type="button" className="pn-btn" onClick={() => setClearingData(true)}>
              Clear…
            </button>
          </div>
        )}
      </div>
      {browserNote && (
        <p className="stg-note" role="status">
          {browserNote}
        </p>
      )}
      {clearingData && (
        <BrowserClearData
          onClose={() => setClearingData(false)}
          onCleared={() => setBrowserNote('Browsing data cleared.')}
        />
      )}
    </Page>
  )
}
