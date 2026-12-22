// Whether a strip window of its own is wanted. Off unless asked for, never
// beside the island (which draws the same cards), and only on a desktop.

export const stripWindowWanted = ({ stripOn = false, islandOn = false, desktop = false } = {}) =>
  stripOn && !islandOn && desktop
