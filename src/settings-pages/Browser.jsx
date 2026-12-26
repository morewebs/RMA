import { useEffect, useState } from 'react'
import { CaretDown } from '@phosphor-icons/react'
import { adblockLine, listLabel, loadAdblock, setAdblock, setAdblockSite, siteOf } from '../browser-adblock.js'
import { hostOf, permissionName, permissionRows } from '../browser-chrome.js'
import { SEARCH_ENGINES } from '../browser-omnibox.js'
import { STARTUP_CHOICES, browserSetting, loadBrowserPrefs, setBrowserPref, setSitePermission, useBrowserPrefs } from '../browser-prefs.js'
import { browserCall } from '../browser-store.js'
import BrowserFilterLists from '../BrowserFilterLists.jsx'
import BrowserImport from '../BrowserImport.jsx'
import { errorCopy } from '../error-copy.js'
import { hasTauri } from '../pick-folder.js'
import { isIOS } from '../platform.js'
import PickerMenu from '../PickerMenu.jsx'
import { SettingsFold, SettingsGroup } from '../settings-controls.jsx'
import Toggle from '../Toggle.jsx'
import { useAnchoredPicker } from '../use-anchored-picker.js'
import Page from './Page.jsx'
import { useEachVisit, usePageReport, usePrefs } from './shell.js'

const LINK_TARGET_CHOICES = [
  { id: 'external', name: 'Default browser' },
  { id: 'browser', name: 'Built-in browser' },
]

export default function Browser() {
  const { prefs, setPref } = usePrefs()
  const menus = useAnchoredPicker('settings')
  useEachVisit(() => menus.close())
  // The store's or the daemon's own words when an action finishes or fails.
  const [browserNote, setBrowserNote] = useState(null)
  // The daemon keeps these; browser-prefs.js shares them with the open browser.
  const browserPrefs = useBrowserPrefs()
  // Ad and tracker blocking (browser-adblock.js): the daemon's state on this
  // computer. Its rows show only where the browser here can block.
  const [adblock, setAdblockStatus] = useState(null)
  const [choosingLists, setChoosingLists] = useState(false)
  // Importing from another browser (browser-import.js): its dialog.
  const [importingBrowser, setImportingBrowser] = useState(false)
  const [siteDraft, setSiteDraft] = useState('')
  const adblockShown = adblock?.supported === true
  useEffect(() => {
    if (!hasTauri) return undefined
    let live = true
    loadBrowserPrefs(browserCall)
    loadAdblock(browserCall)
      .then((status) => {
        if (live) setAdblockStatus(status)
      })
      .catch(() => {
        /* the rows stay absent */
      })
    return () => {
      live = false
    }
  }, [])
  // While a picked list downloads, look again every few seconds so the line
  // under the toggle moves on by itself.
  const adblockUpdating = adblock?.state === 'updating'
  useEffect(() => {
    if (!adblockUpdating) return undefined
    const timer = setInterval(() => {
      loadAdblock(browserCall)
        .then(setAdblockStatus)
        .catch(() => {})
    }, 3000)
    return () => clearInterval(timer)
  }, [adblockUpdating])
  const toggleAdblock = () => {
    setBrowserNote(null)
    setAdblock(browserCall, { on: !adblock.on })
      .then(setAdblockStatus)
      .catch((err) => setBrowserNote(errorCopy(err)))
  }
  const allowAdsOn = (site, allow) => {
    setBrowserNote(null)
    setAdblockSite(browserCall, site, allow)
      .then((status) => {
        setAdblockStatus(status)
        if (allow) setSiteDraft('')
      })
      .catch((err) => setBrowserNote(errorCopy(err)))
  }
  const draftSite = siteOf(siteDraft)
  const pickedLists = adblock?.lists?.filter((l) => l.picked).length ?? 0
  const allowedSites = adblock?.sites?.length ?? 0
  const adblockSummary = `${pickedLists} ${pickedLists === 1 ? 'list' : 'lists'} picked, ${allowedSites} ${allowedSites === 1 ? 'site' : 'sites'} allowed.`
  const searchEngine = browserSetting(browserPrefs.settings, 'search')
  const barEverywhere = browserSetting(browserPrefs.settings, 'bookmarks_bar')
  const agentTabs = browserSetting(browserPrefs.settings, 'agent_tabs')
  const browserStartup = browserSetting(browserPrefs.settings, 'startup')
  // Shown at once; a write the daemon refuses goes back and says why.
  const changeBrowserSetting = (key, value) => {
    setBrowserNote(null)
    setBrowserPref(browserCall, key, value).catch((err) => setBrowserNote(errorCopy(err)))
  }
  // The sites' remembered answers (the permission bar's "Remember for this
  // site"): Reset and the site asks again.
  const sitePermissions = permissionRows(browserPrefs.permissions)
  const resetSitePermission = (p) => {
    setBrowserNote(null)
    setSitePermission(browserCall, p.origin, p.kind, null).catch((err) => setBrowserNote(errorCopy(err)))
  }

  // The browser's settings live where there is a browser, and ad blocking is
  // drawn only where the browser here says it can block.
  usePageReport('browser', {
    absent: [
      !hasTauri && ['browser-search', 'browser-bookmarks-bar', 'browser-permissions', 'browser-startup', 'browser-import', 'browser-agent-tabs'],
      (!hasTauri || isIOS) && 'browser-open-links',
      !adblockShown && ['browser-adblock', 'browser-adblock-lists', 'browser-adblock-sites'],
    ],
    busy: menus.anyOpen,
  })

  return (
    <Page
      id="browser"
      title="Browsing & privacy"
      lead="How the built-in browser searches, restores tabs, blocks trackers, and handles site permissions."
    >
      {hasTauri && (
        <>
          <SettingsGroup>
            {!isIOS && (
              <div className="pn-row" data-stg="browser-open-links">
                <div>
                  <div className="pn-name">Open links in</div>
                  <div className="pn-detail">Where web links in chats and menus open when you click them.</div>
                </div>
                <button
                  type="button"
                  className="pn-btn"
                  {...menus.trigger('browser-open-links')}
                >
                  {LINK_TARGET_CHOICES.find((c) => c.id === prefs.open_links_in)?.name ?? 'Default browser'}
                  <CaretDown size={12} aria-hidden="true" />
                </button>
                {menus.isOpen('browser-open-links') && (
                  <PickerMenu
                    label="Open links in"
                    searchPlaceholder="Search"
                    items={LINK_TARGET_CHOICES}
                    groups={null}
                    selectedId={prefs.open_links_in}
                    onChoose={(id) => {
                      setPref({ open_links_in: id })
                      menus.close()
                    }}
                    {...menus.menu}
                  />
                )}
              </div>
            )}
            <div className="pn-row" data-stg="browser-search">
              <div>
                <div className="pn-name">Search engine</div>
                <div className="pn-detail">What the address bar searches when you type words, not an address.</div>
              </div>
              <button
                type="button"
                className="pn-btn"
                {...menus.trigger('browser-search')}
              >
                {SEARCH_ENGINES[searchEngine].name}
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {menus.isOpen('browser-search') && (
                <PickerMenu
                  label="Search engine"
                  searchPlaceholder="Search engines"
                  items={Object.entries(SEARCH_ENGINES).map(([id, engine]) => ({ id, name: engine.name }))}
                  groups={null}
                  selectedId={searchEngine}
                  onChoose={(id) => {
                    changeBrowserSetting('search', id)
                    menus.close()
                  }}
                  {...menus.menu}
                />
              )}
            </div>
            <div className="pn-row" data-stg="browser-startup">
              <div>
                <div className="pn-name">On startup</div>
                <div className="pn-detail">
                  Your tabs from last time, or a new tab. Private tabs never come back.
                </div>
              </div>
              <button
                type="button"
                className="pn-btn"
                {...menus.trigger('browser-startup')}
              >
                {STARTUP_CHOICES.find((c) => c.id === browserStartup)?.name}
                <CaretDown size={12} aria-hidden="true" />
              </button>
              {menus.isOpen('browser-startup') && (
                <PickerMenu
                  label="On startup"
                  searchPlaceholder="Search"
                  items={STARTUP_CHOICES}
                  groups={null}
                  selectedId={browserStartup}
                  onChoose={(id) => {
                    changeBrowserSetting('startup', id)
                    menus.close()
                  }}
                  {...menus.menu}
                />
              )}
            </div>
            <div className="pn-row" data-stg="browser-bookmarks-bar">
              <div>
                <div className="pn-name">Show bookmarks bar</div>
                <div className="pn-detail">On every page. Off, it shows on the new tab page only.</div>
              </div>
              <Toggle
                checked={barEverywhere}
                onChange={() => changeBrowserSetting('bookmarks_bar', !barEverywhere)}
                label="Show bookmarks bar"
              />
            </div>
            <div className="pn-row" data-stg="browser-import">
              <div>
                <div className="pn-name">Import from another browser</div>
                <div className="pn-detail">
                  Bookmarks and history from Chrome, Edge, Brave, Firefox or Safari on this computer. Only those are
                  read, never sign-ins, passwords or site data.
                </div>
              </div>
              <button
                type="button"
                className="pn-btn"
                onClick={() => {
                  setBrowserNote(null)
                  setImportingBrowser(true)
                }}
              >
                Import…
              </button>
            </div>
          </SettingsGroup>
          <SettingsGroup title="Privacy">
            <div className="pn-row" data-stg="browser-agent-tabs">
              <div>
                <div className="pn-name">Give every chat my tabs and browser tools</div>
                <div className="pn-detail">
                  Every chat can see your open tabs and use the browser. Off, only chats that already used the
                  browser can. Running chats pick this up shortly.
                </div>
              </div>
              <Toggle
                checked={agentTabs}
                onChange={() => changeBrowserSetting('agent_tabs', !agentTabs)}
                label="Give every chat my tabs and browser tools"
              />
            </div>
            {adblockShown && (
              <>
                <div className="pn-row" data-stg="browser-adblock">
                  <div>
                    <div className="pn-name">Block ads and trackers</div>
                    <div className="pn-detail">{adblockLine(adblock)}</div>
                  </div>
                  <Toggle checked={adblock.on} onChange={toggleAdblock} label="Block ads and trackers" />
                </div>
                <SettingsFold title="Filter lists and allowed sites" detail={adblockSummary}>
                <div className="pn-row" data-stg="browser-adblock-lists">
                  <div>
                    <div className="pn-name">Filter lists</div>
                    <div className="pn-detail">
                      {adblock.lists.some((l) => l.picked)
                        ? adblock.lists
                            .filter((l) => l.picked)
                            .map(listLabel)
                            .join(', ')
                        : `None picked. On offer: ${adblock.lists.map(listLabel).join(', ')}.`}
                    </div>
                  </div>
                  <button type="button" className="pn-btn" onClick={() => setChoosingLists(true)}>
                    Choose…
                  </button>
                </div>
                <div className="pn-row pn-row--stack" data-stg="browser-adblock-sites">
                  <div>
                    <div className="pn-name">Sites allowed to show ads</div>
                    <div className="pn-detail">
                      Nothing is blocked on these sites or the pages below them. Your own computer and
                      network are never filtered.
                    </div>
                  </div>
                  {adblock.sites.length > 0 && (
                    <div className="bws-sites">
                      {adblock.sites.map((site) => (
                        <div key={site} className="bws-site">
                          <span className="bws-site-host pv">{site}</span>
                          <button type="button" className="pn-btn" onClick={() => allowAdsOn(site, false)}>
                            Remove
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                  <form
                    className="bws-add"
                    onSubmit={(e) => {
                      e.preventDefault()
                      if (draftSite) allowAdsOn(draftSite, true)
                    }}
                  >
                    <input
                      type="text"
                      value={siteDraft}
                      onChange={(e) => setSiteDraft(e.target.value)}
                      placeholder="example.com"
                      aria-label="A site to allow ads on"
                      spellCheck={false}
                    />
                    <button type="submit" className="pn-btn" disabled={!draftSite}>
                      Allow
                    </button>
                  </form>
                </div>
                </SettingsFold>
              </>
            )}
            <div className="pn-row pn-row--stack" data-stg="browser-permissions">
              <div>
                <div className="pn-name">Site permissions</div>
                <div className="pn-detail">
                  {sitePermissions.length
                    ? 'What you told sites they may or may not use. Reset and the site asks again.'
                    : 'Sites ask before using your camera, microphone, location and the like. Answers you remember show here.'}
                </div>
              </div>
              {sitePermissions.length > 0 && (
                <div className="bws-sites">
                  {sitePermissions.map((p) => (
                    <div key={`${p.origin}|${p.kind}`} className="bws-site">
                      <span className="bws-site-host pv">{hostOf(p.origin) || p.origin}</span>
                      <span className="bws-site-kind">
                        {permissionName(p.kind)}: {p.state === 'allow' ? 'allowed' : 'blocked'}
                      </span>
                      <button type="button" className="pn-btn" onClick={() => resetSitePermission(p)}>
                        Reset
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </SettingsGroup>
        </>
      )}
      {browserNote && (
        <p className="stg-note" role="status">
          {browserNote}
        </p>
      )}
      {choosingLists && adblock && (
        <BrowserFilterLists
          status={adblock}
          onClose={() => setChoosingLists(false)}
          onSaved={setAdblockStatus}
        />
      )}
      {importingBrowser && (
        <BrowserImport onClose={() => setImportingBrowser(false)} onImported={setBrowserNote} />
      )}
    </Page>
  )
}
