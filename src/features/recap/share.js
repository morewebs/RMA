// The 1080 x 1920 picture of a week. The layout, the fitting rules and what
// appears when are adapted from Coucou's share image (MIT, see
// THIRD-PARTY_NOTICES.md); the mark, colours and type are RMA's. Colours come
// from the page's tokens, so the picture follows base.css.

import { SCRIPT_FONTS, t } from '../../i18n/index.js'
import { formatCount, formatDuration, weekRangeLabel } from '../../recap-summary.js'

export const SHARE_W = 1080
export const SHARE_H = 1920

const SANS = `Inter, ${SCRIPT_FONTS}, sans-serif`
const MONO = `'Geist Mono', ${SCRIPT_FONTS}, monospace`
export const FOOTER = 'RMA · rma.moreweb.space'

// Scripts whose letters join or stack, and CJK, are drawn as whole strings.
const WHOLE_SCRIPT = /[\u0590-\u08FF\u0900-\u0DFF\u3000-\u9FFF\uAC00-\uD7AF\uFB1D-\uFEFF]/

const BADGE_H = 66
const BADGE_GAP = 16
const BADGE_RADIUS = 36
const MARK = 200

// The marks, once the fonts have had their chance: a face that will not load
// falls back to the next one and must not take the marks with it.
export async function shareAssets(images, fonts) {
  await Promise.allSettled(fonts)
  return Promise.all(images)
}

export function shareTokens(element = document.documentElement) {
  const style = getComputedStyle(element)
  const read = (name) => style.getPropertyValue(name).trim()
  return {
    canvas: read('--surface-canvas'), ink: read('--text-primary'), muted: read('--text-muted'),
    accent: read('--text-accent'), green: read('--green'), red: read('--red'),
    badge: read('--surface-control'), line: read('--line'),
  }
}

export function shareStats(summary, translate = t) {
  const stats = [
    [formatCount(summary.turnCount), translate('TURNS')],
    [formatCount(summary.filesChanged), translate('FILES')],
  ]
  if (summary.commandsRun > 0) stats.push([formatCount(summary.commandsRun), translate('COMMANDS')])
  return stats
}

export function shareBadges(summary, { hideProjects = false, translate = t } = {}) {
  const badges = []
  if (summary.topApp) badges.push([translate('Top App'), summary.topApp, 'app'])
  if (summary.topProject && !hideProjects) badges.push([translate('Top project'), summary.topProject])
  if (summary.busiestDay) badges.push([translate('Busiest day'), summary.busiestDay])
  if (summary.longestTurnMinutes > 1) badges.push([translate('Longest turn'), formatDuration(summary.longestTurnMinutes)])
  return badges
}

const font = (context, weight, size, family = SANS) => { context.font = `${weight} ${size}px ${family}` }

/** Sets the font, shrinking 2 px at a time down to `minScale` until `text` fits. */
function fit(context, text, weight, size, width, minScale, extra = 0, family = SANS) {
  let at = size
  font(context, weight, at, family)
  while (context.measureText(text).width + extra > width && at > size * minScale) {
    at -= 2
    font(context, weight, at, family)
  }
}

/** A centred caption with letter spacing, drawn character by character. */
function spaced(context, text, centre, y, { weight, size, spacing, width }) {
  const chars = [...text]
  const whole = WHOLE_SCRIPT.test(text)
  const gaps = whole ? 0 : spacing * Math.max(0, chars.length - 1)
  fit(context, text, weight, size, width, 0.6, gaps)
  if (whole) {
    context.textAlign = 'center'
    context.fillText(text, centre, y)
    return
  }
  const widths = chars.map((char) => context.measureText(char).width)
  let at = centre - (widths.reduce((sum, w) => sum + w, 0) + gaps) / 2
  context.textAlign = 'left'
  chars.forEach((char, i) => {
    context.fillText(char, at, y)
    at += widths[i] + spacing
  })
}

function ellipsize(context, text, width) {
  if (context.measureText(text).width <= width) return text
  const chars = [...text]
  while (chars.length > 1 && context.measureText(`${chars.join('')}…`).width > width) chars.pop()
  return `${chars.join('')}…`
}

function badge(context, tokens, left, top, width, label, value, icon) {
  context.fillStyle = tokens.badge
  context.beginPath()
  const r = Math.min(BADGE_RADIUS, BADGE_H / 2)
  const right = left + width
  const bottom = top + BADGE_H
  context.moveTo(left + r, top)
  context.arcTo(right, top, right, bottom, r)
  context.arcTo(right, bottom, left, bottom, r)
  context.arcTo(left, bottom, left, top, r)
  context.arcTo(left, top, right, top, r)
  context.closePath()
  context.fill()
  const middle = top + BADGE_H / 2
  context.textBaseline = 'middle'
  font(context, 400, 24)
  context.fillStyle = tokens.muted
  context.textAlign = 'left'
  context.fillText(label, left + 32, middle)
  const taken = context.measureText(label).width + (icon ? 40 : 0)
  font(context, 600, 24)
  context.fillStyle = tokens.ink
  context.textAlign = 'right'
  const shown = ellipsize(context, value, width - 64 - taken - 16)
  context.fillText(shown, right - 32, middle)
  if (icon) context.drawImage(icon, right - 32 - context.measureText(shown).width - 40, middle - 14, 28, 28)
}

/**
 * Draws the week. `mark` and `appMark` are images the page has loaded; without
 * one its place stays empty and the words still say which App it was.
 */
export function drawShareImage(context, summary, { tokens, hideProjects = false, mark = null, appMark = null, translate = t }) {
  const centre = SHARE_W / 2
  const badges = shareBadges(summary, { hideProjects, translate })
  const decisions = summary.permissionsAllowed + summary.permissionsDenied > 0
  const rows = badges.length + (decisions ? 1 : 0)
  const lines = summary.linesAdded + summary.linesRemoved > 0

  const height = MARK + 20 + 62 + 6 + 36 + 14 + 29 + 80 + 110 + 6 + 26 + 56 + 94
    + (lines ? 24 + 34 : 0)
    + (rows ? 56 + rows * BADGE_H + (rows - 1) * BADGE_GAP : 0)
  const footer = SHARE_H - 84
  let y = Math.max(40, (footer - height) / 2)

  context.fillStyle = tokens.canvas
  context.fillRect(0, 0, SHARE_W, SHARE_H)
  context.textBaseline = 'top'
  if (mark) context.drawImage(mark, centre - MARK / 2, y, MARK, MARK)
  y += MARK + 20

  context.textAlign = 'center'
  context.fillStyle = tokens.ink
  font(context, 600, 52)
  context.fillText('RMA', centre, y)
  y += 62 + 6

  const title = translate('Week in review')
  context.fillStyle = tokens.muted
  fit(context, title, 500, 30, SHARE_W - 120, 0.6)
  context.fillText(title, centre, y)
  y += 36 + 14

  context.fillStyle = tokens.accent
  font(context, 400, 24)
  context.fillText(weekRangeLabel(summary), centre, y)
  y += 29 + 80

  const time = formatDuration(summary.totalMinutes)
  context.fillStyle = tokens.ink
  fit(context, time, 600, 100, SHARE_W - 120, 0.4)
  context.fillText(time, centre, y)
  y += 110 + 6
  context.fillStyle = tokens.muted
  spaced(context, translate('TIME APPS WORKED'), centre, y, { weight: 600, size: 22, spacing: 3, width: SHARE_W - 120 })
  y += 26 + 56

  const stats = shareStats(summary, translate)
  const column = (SHARE_W - 80) / stats.length
  stats.forEach(([value, label], i) => {
    const middle = 40 + column * (i + 0.5)
    if (i > 0) {
      context.fillStyle = tokens.line
      context.fillRect(40 + column * i, y + 7, 1, 80)
    }
    context.fillStyle = tokens.ink
    context.textAlign = 'center'
    fit(context, value, 600, 64, column - 24, 0.5)
    context.fillText(value, middle, y)
    context.fillStyle = tokens.muted
    spaced(context, label, middle, y + 72, { weight: 600, size: 18, spacing: 2, width: column - 24 })
  })
  y += 94

  if (lines) {
    y += 24
    const added = `+${formatCount(summary.linesAdded)}`
    const removed = `−${formatCount(summary.linesRemoved)}`
    font(context, 400, 28, MONO)
    const first = context.measureText(added).width
    const start = centre - (first + 24 + context.measureText(removed).width) / 2
    context.textAlign = 'left'
    context.fillStyle = tokens.green
    context.fillText(added, start, y)
    context.fillStyle = tokens.red
    context.fillText(removed, start + first + 24, y)
    y += 34
  }

  if (rows) {
    y += 56
    const left = 60
    const width = SHARE_W - left * 2
    for (const [label, value, kind] of badges) {
      badge(context, tokens, left, y, width, label, value, kind === 'app' ? appMark : null)
      y += BADGE_H + BADGE_GAP
    }
    if (decisions) {
      const half = (width - BADGE_GAP) / 2
      badge(context, tokens, left, y, half, translate('Approved'), formatCount(summary.permissionsAllowed))
      badge(context, tokens, left + half + BADGE_GAP, y, half, translate('Denied'), formatCount(summary.permissionsDenied))
    }
  }

  context.textBaseline = 'top'
  context.textAlign = 'center'
  context.fillStyle = tokens.muted
  font(context, 400, 20, MONO)
  context.fillText(FOOTER, centre, footer)
}

export function shareFileName(week) {
  return /^\d{4}-\d{2}-\d{2}$/.test(week ?? '') ? `RMA week in review ${week}.png` : 'RMA week in review.png'
}

/** True when the picture is on the clipboard. */
export async function copyShareImage(canvas, {
  clipboard = globalThis.navigator?.clipboard,
  Item = globalThis.ClipboardItem,
} = {}) {
  if (!Item || !clipboard?.write) return false
  try {
    // The blob is handed over as a promise, inside the press that allows it.
    const blob = new Promise((resolve, reject) => canvas.toBlob((made) => (made ? resolve(made) : reject(new Error('no image'))), 'image/png'))
    await clipboard.write([new Item({ 'image/png': blob })])
    return true
  } catch {
    return false
  }
}
