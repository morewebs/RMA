// A folder's rows: their order, their words, and what kind of thing each is.

const names = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
export const compareNames = (a, b) => names.compare(a, b)

export const SORTS = [
  { id: 'name', name: 'Name' },
  { id: 'time', name: 'Last changed' },
  { id: 'size', name: 'Size' },
  { id: 'kind', name: 'Kind' },
]

const endingOf = (name) => {
  const dot = name.lastIndexOf('.')
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : ''
}

const BY = {
  name: () => 0,
  time: (a, b) => b.modified_ms - a.modified_ms,
  size: (a, b) => (a.folder ? 0 : b.size - a.size),
  kind: (a, b) => names.compare(endingOf(a.name), endingOf(b.name)),
}

/** Folders first, whatever the order: `down` turns it around within each. */
export function sortRows(entries, { by = 'name', down = false } = {}) {
  const compare = BY[by] ?? BY.name
  const turn = down ? -1 : 1
  return [...entries].sort((a, b) => (
    Number(b.folder) - Number(a.folder) || turn * (compare(a, b) || names.compare(a.name, b.name))
  ))
}

/** Hidden ones go unless asked for, but never one that git calls changed. */
export function visibleRows(entries, { hidden = false, filter = '', changes = {} } = {}) {
  const words = filter.trim().toLowerCase().split(/\s+/).filter(Boolean)
  return entries.filter((entry) => {
    if (words.length) return words.every((word) => entry.name.toLowerCase().includes(word)) && (hidden || !entry.hidden || words.some((word) => word.startsWith('.')))
    return hidden || !entry.hidden || Boolean(changes[entry.name] && !entry.folder)
  })
}

const CHANGED = {
  modified: 'changed', changed: 'changed', added: 'new', untracked: 'new', copied: 'new',
  deleted: 'deleted', renamed: 'renamed', conflicted: 'conflict', unmerged: 'conflict', conflict: 'conflict',
}
export const changeWord = (change) => (change ? CHANGED[change] ?? 'changed' : null)

/** Files git knows as deleted are not in the folder any more, but they are news. */
export function deletedNames(entries, changes = {}) {
  const here = new Set(entries.map((entry) => entry.name))
  return Object.keys(changes).filter((name) => changes[name] === 'deleted' && !here.has(name)).sort(compareNames)
}

const UNITS = ['KB', 'MB', 'GB', 'TB']
export function sizeWord(bytes) {
  if (!Number.isFinite(bytes) || bytes < 0) return ''
  if (bytes < 1024) return `${bytes} B`
  let value = bytes
  let unit = -1
  do {
    value /= 1024
    unit += 1
  } while (value >= 999.5 && unit < UNITS.length - 1)
  return `${value < 9.95 ? value.toFixed(1).replace(/\.0$/, '') : Math.round(value)} ${UNITS[unit]}`
}

const DAY = 86_400_000
const startOfDay = (ms) => new Date(ms).setHours(0, 0, 0, 0)

/** When it changed, in the fewest words: `now`, `4 min`, `2 h`, `Yesterday`, a date. */
export function timeWord(ms, now = Date.now()) {
  if (!ms) return ''
  const past = now - ms
  if (past < 60_000 && past > -60_000) return 'now'
  if (past > 0 && past < 3_600_000) return `${Math.floor(past / 60_000)} min`
  const days = Math.round((startOfDay(now) - startOfDay(ms)) / DAY)
  if (past > 0 && days === 0) return `${Math.floor(past / 3_600_000)} h`
  if (days === 1) return 'Yesterday'
  const date = new Date(ms)
  const year = date.getFullYear() === new Date(now).getFullYear() ? {} : { year: 'numeric' }
  return date.toLocaleDateString(undefined, { day: 'numeric', month: 'short', ...year })
}

const KINDS = [
  ['picture', 'png jpg jpeg gif webp avif bmp ico svg'],
  ['video', 'mp4 webm mov m4v ogv mkv'],
  ['sound', 'mp3 wav ogg m4a flac aac opus'],
  ['pdf', 'pdf'],
  ['words', 'md markdown mdx'],
  ['page', 'html htm'],
  ['archive', 'zip tar gz tgz xz bz2 zst 7z rar'],
  ['program', 'exe dll so dylib bin msi dmg deb rpm wasm class o a pyc'],
  ['database', 'db sqlite sqlite3'],
  ['code', 'js jsx mjs cjs ts tsx mts cts json jsonc css scss less vue svelte py rb go rs java kt swift c h cc cpp hpp cs php sh bash zsh fish ps1 bat cmd sql yaml yml toml xml lua r jl dart ex exs erl hs ml clj scala pl gradle tf proto graphql lock'],
]
const KIND = new Map(KINDS.flatMap(([kind, endings]) => endings.split(' ').map((ending) => [ending, kind])))
export const kindOf = (name) => KIND.get(endingOf(name)) ?? 'text'

const MIMES = {
  png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', avif: 'image/avif', bmp: 'image/bmp',
  ico: 'image/x-icon', svg: 'image/svg+xml', mp4: 'video/mp4', m4v: 'video/mp4', webm: 'video/webm', mov: 'video/quicktime', ogv: 'video/ogg',
  mkv: 'video/x-matroska', mp3: 'audio/mpeg', wav: 'audio/wav', ogg: 'audio/ogg', m4a: 'audio/mp4', flac: 'audio/flac', aac: 'audio/aac',
  opus: 'audio/ogg', pdf: 'application/pdf',
}
export const mimeOf = (name) => MIMES[endingOf(name)] ?? 'application/octet-stream'

/** What opens as text. A file with no known ending is tried as text first. */
export const readsAsText = (name) => ['words', 'page', 'code', 'text'].includes(kindOf(name)) || endingOf(name) === 'svg'
/** What is shown as it looks, with its text one press away. */
export const looksLike = (name) => ['words', 'page'].includes(kindOf(name)) || endingOf(name) === 'svg'

export function mostlyPictures(entries) {
  const files = entries.filter((entry) => !entry.hidden)
  const pictures = files.filter((entry) => !entry.folder && kindOf(entry.name) === 'picture').length
  return pictures >= 4 && pictures / files.length >= 0.7
}

/**
 * A long name in two parts, so that what is cut away is its middle: the ending
 * stays in sight. Words written from right to left stay whole.
 */
export function splitName(name, folder = false) {
  const letters = Array.from(name)
  if (letters.length < 20 || /[\u0590-\u08ff]/.test(name)) return [name, '']
  const ending = folder ? '' : endingOf(name)
  const tail = (ending && ending.length <= 8 ? ending.length + 1 : 0) + 4
  return [letters.slice(0, -tail).join(''), letters.slice(-tail).join('')]
}

const many = (n, one, more) => `${n.toLocaleString()} ${n === 1 ? one : more}`
export const itemsWord = (n) => many(n, 'item', 'items')

/** The names themselves, where there is a line for them. */
export const namesWord = (entries) => {
  const names = entries.map((entry) => entry.name)
  return names.length < 4 ? names.join(', ') : `${names.slice(0, 2).join(', ')} and ${names.length - 2} more`
}
/** `tax.ts`, or `3 items`: what a menu, a note or a question calls a choice. */
export const choiceWord = (entries) => (entries.length === 1 ? entries[0].name : itemsWord(entries.length))
