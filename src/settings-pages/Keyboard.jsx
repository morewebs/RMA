import { useEffect, useMemo, useState } from 'react'
import { MagnifyingGlass, X } from '@phosphor-icons/react'
import { isMac, useKeyboard } from '../keyboard.jsx'
import { hasTauri } from '../pick-folder.js'
import { isMobile } from '../platform.js'
import { BROWSER_ACTIONS, CATALOG, GROUPS, ISLAND_ACTIONS, captureRefusal, comboFromEvent, comboLabel, isOverridden, shownActions } from '../shortcuts.js'
import Page from './Page.jsx'
import { useEachVisit, usePageReport } from './shell.js'

// The browser's keys are listed only where there is a browser: the desktop
// app, not a phone or a plain browser tab.
const BROWSER_KEYS = hasTauri && !isMobile

/** `linked` is the row a link or a search landed on, which is listed even without a key. */
export default function Keyboard({ linked = null }) {
  const [shortcutQuery, setShortcutQuery] = useState('')
  useEachVisit(() => setShortcutQuery(''))
  // The action waiting for its new keys, and the last move's note ("moved from
  // New chat") under the action that took the key.
  const kb = useKeyboard()
  const [capturing, setCapturing] = useState(null)
  const [moved, setMoved] = useState(null)
  // Why the last key pressed in the capture was refused, shown under the row
  // that is waiting for keys. Cleared when the capture ends or a key is taken.
  const [refused, setRefused] = useState(null)

  // While an action waits for its keys, every keystroke is the binding:
  // Esc cancels, Backspace or Delete clears the key, a lone modifier
  // waits for the rest. A click anywhere else cancels too.
  useEffect(() => {
    if (!capturing || !kb) return
    kb.setCapturing(true)
    const onKey = (e) => {
      e.preventDefault()
      e.stopPropagation()
      const bare = !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey
      if (e.key === 'Escape' && bare) {
        setRefused(null)
        setCapturing(null)
        return
      }
      if ((e.key === 'Backspace' || e.key === 'Delete') && bare) {
        kb.unbind(capturing)
        setMoved(null)
        setRefused(null)
        setCapturing(null)
        return
      }
      const combo = comboFromEvent(e, isMac)
      if (!combo) return
      // A key the dispatcher would never deliver while the user types is not
      // a binding this page may store: it would draw a key that never runs
      // where the message is written. The capture stays open so the next
      // keypress can be the one that works.
      const refusal = captureRefusal(combo)
      if (refusal) {
        setRefused(refusal)
        return
      }
      setRefused(null)
      const displaced = kb.rebind(capturing, combo)
      setMoved(
        displaced.length
          ? { id: capturing, from: displaced.map((id) => CATALOG.find((a) => a.id === id)?.label ?? id).join(', ') }
          : null,
      )
      setCapturing(null)
    }
    const onDown = () => {
      setRefused(null)
      setCapturing(null)
    }
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('mousedown', onDown, true)
    return () => {
      kb.setCapturing(false)
      window.removeEventListener('keydown', onKey, true)
      window.removeEventListener('mousedown', onDown, true)
    }
  }, [capturing, kb])

  // The page's own filter: an action answers by its name, its group, and both
  // spellings of its key, and the row being rebound stays on screen while its
  // old keys stop matching.
  const keyboardFilter = shortcutQuery.trim().toLowerCase()
  // An action with no key is listed when it is asked for: by the filter, by a
  // link to it, or by the button under the list.
  const [showKeyless, setShowKeyless] = useState(false)
  const linkedKey = typeof linked === 'string' && linked.startsWith('keyboard-') ? linked.slice('keyboard-'.length) : null
  const keylessCount = shownActions(BROWSER_KEYS).filter((a) => !kb?.bindings?.[a.id]).length
  const keyboardGroups = useMemo(() => {
    const words = keyboardFilter.split(/\s+/).filter(Boolean)
    return GROUPS.map((group) => ({
      ...group,
      actions: shownActions(BROWSER_KEYS).filter((a) => {
        if (a.group !== group.id) return false
        const combo = kb?.bindings?.[a.id] ?? null
        if (capturing === a.id) return true
        if (!words.length) {
          return Boolean(combo) || showKeyless || linkedKey === a.id || isOverridden(kb?.overrides ?? {}, a.id)
        }
        const hay = [
          a.label,
          group.label,
          combo ? comboLabel(combo, isMac) : '',
          combo ?? '',
          combo ? '' : 'no key unbound',
        ]
          .join(' ')
          .toLowerCase()
        return words.every((word) => hay.includes(word))
      }),
    })).filter((group) => group.actions.length > 0)
  }, [keyboardFilter, kb, capturing, showKeyless, linkedKey])
  const shortcutCount = keyboardGroups.reduce((sum, group) => sum + group.actions.length, 0)

  usePageReport('keyboard', {
    absent: [
      !(kb?.staleBindings?.length > 0) && 'keyboard-stale',
      // "Reset every shortcut" is in the bar only while some key has been
      // changed: with the defaults in place there is nothing to reset.
      !(Object.keys(kb?.overrides ?? {}).length > 0) && 'keyboard-reset',
      // The Browser and Island groups are listed only where there is a browser.
      !BROWSER_KEYS && [...BROWSER_ACTIONS, ...ISLAND_ACTIONS].map((a) => `keyboard-${a.id}`),
    ],
    busy: Boolean(capturing),
  })

  if (!kb) return null
  return (
    <Page
      id="keyboard"
      title="Keyboard shortcuts"
      lead="Click an action, then press its new keys. A key another action holds moves here. Backspace clears a key, Esc cancels."
    >
      <div className="stg-kb-bar">
        <label className="stg-kb-filter">
          <MagnifyingGlass size={13} className="stg-search-icon" />
          <input
            type="search"
            value={shortcutQuery}
            onChange={(e) => setShortcutQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault()
                e.stopPropagation()
                if (shortcutQuery) setShortcutQuery('')
                else e.currentTarget.blur()
              }
            }}
            placeholder="Filter shortcuts"
            aria-label="Filter keyboard shortcuts"
            spellCheck={false}
          />
          {shortcutQuery && (
            <button
              type="button"
              className="stg-kb-clear"
              onClick={() => setShortcutQuery('')}
              title="Clear the filter"
              aria-label="Clear the filter"
            >
              <X size={11} weight="bold" />
            </button>
          )}
        </label>
        {shortcutQuery && (
          <span className="stg-kb-count" aria-live="polite">
            {shortcutCount} of {shownActions(BROWSER_KEYS).length}
          </span>
        )}
        {Object.keys(kb.overrides).length > 0 && (
          <button
            type="button"
            className="pn-btn"
            onClick={() => {
              kb.resetAll()
              setMoved(null)
            }}
            title="Puts every key back to its default and touches nothing else."
          >
            Reset every shortcut
          </button>
        )}
      </div>
      {keyboardGroups.length === 0 ? (
        <div className="stg-empty">
          <p className="stg-empty-name">Nothing matches "{shortcutQuery.trim()}".</p>
          <p className="stg-empty-detail">
            Search an action, a group, or a key like "Ctrl+N".
          </p>
        </div>
      ) : (
        keyboardGroups.map((group) => (
          <div key={group.id} className="kb-block">
            <h3 className="kb-group-label">{group.label}</h3>
            {group.id === 'browser' && (
              <div className="pn-detail kb-group-note">
                These act while the browser has focus. Everywhere else the same keys keep their meaning above.
                From a page, a key reaches the browser only if it is one the browser listens for.
              </div>
            )}
            {group.id === 'island' && (
              <div className="pn-detail kb-group-note">
                These act while the open island has the keyboard: after its shortcut, or while you answer there.
              </div>
            )}
            <div className="pn-list pn-list--tight kb-set">
            {group.actions.map((a) => (
              <div className="pn-row" key={a.id} data-stg={`keyboard-${a.id}`}>
                <div>
                  <div className="pn-name">{a.label}</div>
                  {moved?.id === a.id && <div className="pn-detail">Moved from {moved.from}.</div>}
                  {refused && capturing === a.id && <div className="pn-detail">{refused}</div>}
                </div>
                <div className="pn-actions">
                  {isOverridden(kb.overrides, a.id) && (
                    <button
                      type="button"
                      className="pn-btn"
                      onClick={() => {
                        kb.reset(a.id)
                        setMoved(null)
                      }}
                    >
                      Reset
                    </button>
                  )}
                  <button
                    type="button"
                    className={capturing === a.id ? 'pn-btn on' : 'pn-btn'}
                      data-binding-set={capturing !== a.id && Boolean(kb.bindings[a.id]) || undefined}
                    // Its own mousedown would cancel the capture it starts.
                    onMouseDown={(e) => e.stopPropagation()}
                    onClick={() => setCapturing(capturing === a.id ? null : a.id)}
                  >
                    {capturing === a.id ? (
                      'Press keys…'
                    ) : kb.bindings[a.id] ? (
                      <span className="kb-combo">
                        {comboLabel(kb.bindings[a.id], isMac).split(/\+(?=.)/).map((key, i) => <kbd key={i} className="kb-keys">{key}</kbd>)}
                      </span>
                    ) : (
                      'No key'
                    )}
                  </button>
                </div>
              </div>
            ))}
            </div>
          </div>
        ))
      )}
      {!keyboardFilter && keylessCount > 0 && (
        <button type="button" className="pn-btn stg-kb-more" aria-expanded={showKeyless} onClick={() => setShowKeyless(!showKeyless)}>
          {showKeyless ? 'Hide actions without a key' : `Show ${keylessCount} actions without a key`}
        </button>
      )}
      {kb.staleBindings?.length > 0 && (
        // A saved key whose action this build no longer has. Deliberately
        // outside the filtered groups: it is not an action, so a search
        // for actions must not hide it, and its "Saved" label is what
        // keeps it from reading as a match. It names no action - the
        // action is gone - so it shows the key and a way to forget it.
        <div className="kb-block">
          <h3 className="kb-group-label">Saved</h3>
          <div className="pn-list pn-list--tight kb-set">
          <div className="pn-row" data-stg="keyboard-stale">
            <div>
              <div className="pn-name">Saved shortcut for an action this build no longer has</div>
              <div className="pn-detail">
                {kb.staleBindings
                  .map((b) => (b.combo ? comboLabel(b.combo, isMac) : 'no key'))
                  .join(', ')}
              </div>
            </div>
            <div className="pn-actions">
              <button type="button" className="pn-btn" onClick={() => kb.clearStale()}>
                Clear
              </button>
            </div>
          </div>
          </div>
        </div>
      )}
    </Page>
  )
}
