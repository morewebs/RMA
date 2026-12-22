// The choice of a look: "auto", "none" or "look:<id>", what it shows, and a
// look tried on while the pointer rests on it. Pure.

import { t } from '../../i18n/index.js'
import { seasonalLook } from './seasonal.js'

export const PREFIX = 'look:'

/** Anything unknown, or a file that is gone, reads as Auto. */
export function parseChoice(raw, has) {
  if (raw === 'auto' || raw === 'none') return raw
  if (typeof raw === 'string' && raw.startsWith(PREFIX) && has(raw.slice(PREFIX.length))) return raw
  return 'auto'
}

export const choices = (ids) => ['auto', 'none', ...ids.map((id) => PREFIX + id)]

/** The look's id a choice puts on, or null. */
export function wornId(choice, date = new Date()) {
  if (choice === 'none') return null
  return choice === 'auto' ? seasonalLook(date) : choice.slice(PREFIX.length)
}

/** The header's words: the hovered tile's name, else the current choice. */
export function headerText({ hovered = null, choice, date = new Date(), nameOf }) {
  const named = (value) => {
    if (value === 'none') return t('None')
    return nameOf(value.slice(PREFIX.length))
  }
  const season = () => {
    const id = seasonalLook(date)
    return id ? nameOf(id) : t('None')
  }
  if (hovered) return hovered === 'auto' ? t('Auto · follows the seasons (now: {look})', { look: season() }) : named(hovered)
  return choice === 'auto' ? t('Auto · {look}', { look: season() }) : named(choice)
}
