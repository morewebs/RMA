/**
 * Which entry of the display list a saved choice shows as. The shell marks the
 * one it still matches after displays were rearranged or rescaled.
 */
export function shownDisplay(pref, displays) {
  if (!pref.startsWith('at:') || !displays) return { id: pref, gone: false }
  const found = displays.find((d) => d.key === pref) ?? displays.find((d) => d.chosen)
  return { id: found?.key ?? pref, gone: !found }
}
