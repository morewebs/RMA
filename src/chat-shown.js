// The plain half of chat-media.jsx: what an agent put in front of the user,
// as the cards that stand in the conversation. No DOM, so it is tested.

const PICTURE = /^image\//
const SOUND = /^audio\//
const FILM = /^video\//

/** How a kept file is drawn: 'picture', 'audio', 'video' or 'document'. */
export function mediaKind(mime) {
  if (PICTURE.test(mime)) return 'picture'
  if (SOUND.test(mime)) return 'audio'
  if (FILM.test(mime)) return 'video'
  return 'document'
}

const WORDS = {
  'application/pdf': 'PDF',
  'text/html': 'Web page',
  'text/markdown': 'Markdown',
  'text/plain': 'Text',
}

/** What a kept file is, in a word or two. */
export function mediaWord(mime) {
  return WORDS[mime] ?? { picture: 'Picture', audio: 'Audio', video: 'Video', document: 'File' }[mediaKind(mime)]
}

export function sizeLabel(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return ''
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1).replace(/\.0$/, '')} MB`
}

/** The agent's `show`, by any of the names an App gives RMA's tools. */
export function isShowTool(name) {
  return /^(?:mcp__openremote__|openremote[_.:/-]+)?show$/.test(name ?? '')
}

/** A step that makes or changes an artifact, by any App's name for it. */
export function isArtifactTool(name) {
  return /^(?:mcp__openremote__|openremote[_.:/-]+)?artifact_(create|edit|patch)$/.exec(name ?? '')?.[1] ?? null
}

/** The cards of one step: kinds this build does not know are left out. */
export function cardsOf(item) {
  if (item?.kind !== 'tool' || !Array.isArray(item.shown)) return []
  return item.shown.filter((card) =>
    (card?.type === 'media' && typeof card.blob === 'string' && typeof card.mime === 'string')
    || (card?.type === 'link' && /^https?:\/\//i.test(card.url ?? ''))
    || (card?.type === 'artifact' && typeof card.id === 'string'))
}

/**
 * Where a turn's cards stand. An artifact changed again in the same turn
 * brings its first card up to date instead of adding another, so the card a
 * person is looking at stays where it is. Returns a function that takes a
 * step and gives the cards new to the conversation; `null` starts a turn.
 */
export function cardPlacer() {
  let artifacts = new Map()
  return (item) => {
    if (item == null) {
      artifacts = new Map()
      return []
    }
    const fresh = []
    for (const card of cardsOf(item)) {
      const standing = card.type === 'artifact' ? artifacts.get(card.id) : null
      if (standing) {
        Object.assign(standing, card, { caption: card.caption ?? standing.caption })
        continue
      }
      const placed = { ...card }
      if (card.type === 'artifact') artifacts.set(card.id, placed)
      fresh.push(placed)
    }
    return fresh
  }
}

/** One card in words, for a copy of the chat. */
export function cardLine(card) {
  const what = card.type === 'media' ? card.name : card.type === 'link' ? card.url : card.title
  const kind = card.type === 'media' ? mediaWord(card.mime) : card.type === 'link' ? 'Link' : 'Artifact'
  return `[${kind}: ${what}]${card.caption ? ` ${card.caption}` : ''}`
}

/**
 * A file reference as the preview opens it: the path without the line it
 * points at (`src/a.js:12`, `src/a.js:12:4`, `src/a.js#L12`), and that line.
 */
export function fileAddress(raw) {
  const text = String(raw ?? '')
  const match = /^(.*?[^:\\/])(?::(\d+)(?:[:-]\d+)?|#L(\d+)(?:-L?\d+)?)$/.exec(text)
  // `C:12` is a drive and a name, not a line.
  if (!match || /^[a-z]$/i.test(match[1])) return { path: text, line: null }
  return { path: match[1], line: Number(match[2] ?? match[3]) || null }
}

/// Lines a text preview draws at once: enough to read around in, few enough
/// that a 10 MB log opens at once.
const MOST_LINES = 2000

/** The stretch of a text a preview draws, around `line` when one is asked
 *  for: `{ lines, from, total }`, `from` counting from 1. */
export function linesAround(text, line = null, most = MOST_LINES) {
  const all = String(text ?? '').replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n')
  const latest = Math.max(0, all.length - most)
  const start = line ? Math.min(Math.max(0, line - 1 - Math.floor(most / 2)), latest) : 0
  return { lines: all.slice(start, start + most), from: start + 1, total: all.length }
}

/** The pictures a run of steps answered with, oldest first, each once. One
 *  that was shown to the user stands in the conversation and is left out. */
export function picturesOf(items) {
  const pictures = []
  for (const item of items ?? []) {
    if (item?.kind !== 'tool' || cardsOf(item).length) continue
    for (const image of item.images ?? []) {
      if (!pictures.some((seen) => seen.blob === image.blob)) pictures.push(image)
    }
  }
  return pictures
}

/** A list cut into runs: neighbours for which `joins` holds stay together
 *  (`tiles: true`), every other item is a run of its own. */
export function runsOf(items, joins) {
  const runs = []
  for (const item of items) {
    const tiles = joins(item)
    if (tiles && runs.at(-1)?.tiles) runs.at(-1).items.push(item)
    else runs.push({ tiles, items: [item] })
  }
  return runs
}
