// A card that has just appeared under the pointer takes no click and no key
// for a moment, so one meant for what was there before cannot answer it.

export const CLICK_GUARD_MS = 600

export const armedAt = (shownAt, now) => now - shownAt >= CLICK_GUARD_MS
