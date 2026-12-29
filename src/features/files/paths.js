// Paths of another computer, which may write them another way than this one.

export const isWindowsPath = (path) => /^[a-z]:([\\/]|$)/i.test(path) || path.startsWith('\\\\')

const slashOf = (path) => (isWindowsPath(path) ? '\\' : '/')
const splitter = (path) => (isWindowsPath(path) ? /[\\/]+/ : /\/+/)

/** `C:\`, `\\server\share\` or `/`, and the names after it. */
function cut(path) {
  if (!isWindowsPath(path)) return { root: '/', names: path.split('/').filter(Boolean) }
  if (path.startsWith('\\\\')) {
    const [server = '', share = '', ...names] = path.slice(2).split(splitter(path)).filter(Boolean)
    return { root: `\\\\${server}\\${share}`, names }
  }
  const [drive, ...names] = path.split(splitter(path)).filter(Boolean)
  return { root: `${drive}\\`, names }
}

const put = (root, names, slash) => {
  if (!names.length) return root
  return `${root.endsWith(slash) ? root : root + slash}${names.join(slash)}`
}

export function joinPath(folder, ...names) {
  const { root, names: held } = cut(folder)
  return put(root, [...held, ...names.flatMap((name) => name.split(splitter(folder)).filter(Boolean))], slashOf(folder))
}

export function nameOf(path) {
  const { root, names } = cut(path)
  return names.at(-1) ?? root
}

/** The folder a path is in, or null at the top. */
export function parentOf(path) {
  const { root, names } = cut(path)
  return names.length ? put(root, names.slice(0, -1), slashOf(path)) : null
}

// Windows and a Mac's usual disk do not tell capitals apart, a Linux one does.
const same = (a, b, path) => (isWindowsPath(path) ? a.toLowerCase() === b.toLowerCase() : a === b)

/** The names that lead from `folder` to `path`, or null when it is not inside. */
export function namesBelow(folder, path) {
  const from = cut(folder)
  const to = cut(path)
  if (!same(from.root, to.root, folder) || to.names.length < from.names.length) return null
  if (!from.names.every((name, i) => same(name, to.names[i], folder))) return null
  return to.names.slice(from.names.length)
}

export const isInside = (folder, path) => namesBelow(folder, path) !== null
export const samePath = (a, b) => namesBelow(a, b)?.length === 0

/** The deepest of `bases` that holds `path`, such as the project a folder is in. */
export const closest = (bases, path) => bases
  .filter((base) => base?.path && isInside(base.path, path))
  .sort((a, b) => cut(b.path).names.length - cut(a.path).names.length)[0]

/**
 * The parts of a path that can each be pressed. Under `base` (a project, or the
 * home folder as `~`) they start there; what is above it is reached with Up.
 */
export function crumbsOf(path, bases = []) {
  const slash = slashOf(path)
  const under = closest(bases, path)
  const { root, names } = cut(path)
  const start = under ? cut(under.path).names.length : 0
  const first = under ? { name: under.name, path: under.path } : { name: root, path: root }
  return [first, ...names.slice(start).map((name, i) => ({ name, path: put(root, names.slice(0, start + i + 1), slash) }))]
}

/** `/home/sam/shop` as `~/shop`, for a line that only names a place. */
export function shortPath(path, home) {
  const below = home ? namesBelow(home, path) : null
  if (below === null) return path
  return ['~', ...below].join(slashOf(path))
}

/** What was typed, as a path of the computer that `folder` is on. Null when it says nothing. */
export function typedPath(text, folder, home = null) {
  const typed = text.trim().replace(/^(["'])(.*)\1$/, '$2')
  if (!typed) return null
  let from = cut(folder)
  let rest = typed
  if (/^~([\\/]|$)/.test(typed)) {
    if (!home) return null
    from = cut(home)
    rest = typed.slice(1)
  } else if (isWindowsPath(typed)) {
    const { root, names } = cut(typed)
    from = { root, names: [] }
    rest = names.join('\\')
  } else if (/^[\\/]/.test(typed)) from = { root: from.root, names: [] }
  const names = [...from.names]
  for (const name of rest.split(splitter(from.root)).filter(Boolean)) {
    if (name === '..') names.pop()
    else if (name !== '.') names.push(name)
  }
  return put(from.root, names, slashOf(from.root))
}

/** Why a name cannot be given, or null. The computer itself has the last word. */
export function nameProblem(name, folder) {
  if (!name.trim()) return 'Type a name.'
  if (name === '.' || name === '..') return `${name} is not a name.`
  const bad = isWindowsPath(folder) ? /[\\/:*?"<>|]/ : /\//
  const found = name.match(bad)?.[0]
  if (found) return `A name cannot have ${found} in it.`
  if (isWindowsPath(folder) && /[. ]$/.test(name)) return 'A name on Windows cannot end with a dot or a space.'
  return null
}

/** The part of a file's name that is typed over first: all but the ending. */
export function stemLength(name, folder) {
  const dot = name.lastIndexOf('.')
  return folder || dot <= 0 ? name.length : dot
}

/** A name nobody in `taken` has: `a.txt`, `a 2.txt`, `a 3.txt`. */
export function freeName(name, taken, folder = false) {
  const used = new Set([...taken].map((each) => each.toLowerCase()))
  if (!used.has(name.toLowerCase())) return name
  const at = stemLength(name, folder)
  for (let n = 2; ; n += 1) {
    const next = `${name.slice(0, at)} ${n}${name.slice(at)}`
    if (!used.has(next.toLowerCase())) return next
  }
}
