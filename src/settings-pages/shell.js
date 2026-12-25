// What the Settings pages share with the window around them (SettingsView).

import { createContext, useContext, useEffect, useLayoutEffect, useState } from 'react'
import { loadPrefs, savePrefs } from '../settings.js'

/**
 * `off(id)` says a page is not on screen, `open(id, key)` goes to one, `visit`
 * moves each time a page is chosen, `report` is usePageReport's and
 * `focusPage` gives the page the keyboard when the pressed control is gone.
 */
export const SettingsShell = createContext(null)
export const useShell = () => useContext(SettingsShell)

/**
 * What the window must know about a page. `absent` holds the search keys of the
 * rows it does not draw now: a result that lands nowhere is dead UI. `busy` is
 * true while a menu, a dialog or a key capture has the keyboard.
 */
export function usePageReport(page, { absent = [], busy = false }) {
  const { report } = useShell()
  const rows = absent.flat().filter(Boolean).join(' ')
  useLayoutEffect(() => {
    report(page, { rows, busy })
  }, [report, page, rows, busy])
}

/** Runs `reset` each time a page is chosen: an armed row or an old note does not wait there. */
export function useEachVisit(reset) {
  const { visit } = useShell()
  // Only a new visit resets the page, not a new function.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useLayoutEffect(() => reset(), [visit])
}

/**
 * This device's preferences, and the one line for a setting whose write did
 * not land: a row the shell refused, or a preference the storage refused.
 */
export function usePrefs() {
  const [prefs, setPrefs] = useState(() => loadPrefs())
  const [note, setNote] = useState(null)
  useEachVisit(() => setNote(null))
  const setPref = (partial) => {
    const landed = savePrefs(partial)
    // The rows re-read the stored value, so a refused write leaves them showing
    // the value from before. The note is what tells the press was heard and not
    // kept; a write that landed clears it again.
    setPrefs(loadPrefs())
    setNote(landed ? null : 'The console could not save that setting, so it is unchanged.')
    return landed
  }
  return { prefs, setPref, note, setNote }
}

/**
 * Moves whenever the window is looked at again. A row that reads a fact which
 * can change outside Settings asks again then, instead of showing what was
 * true when Settings opened.
 */
export function useFocusTick() {
  const [focusTick, setFocusTick] = useState(0)
  useEffect(() => {
    const bump = () => {
      if (!document.hidden) setFocusTick((n) => n + 1)
    }
    window.addEventListener('focus', bump)
    document.addEventListener('visibilitychange', bump)
    return () => {
      window.removeEventListener('focus', bump)
      document.removeEventListener('visibilitychange', bump)
    }
  }, [])

  return focusTick
}
