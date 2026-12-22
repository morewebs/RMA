// The folders offered for starting an App in a terminal: the ones it ran in,
// newest first. Pure; nothing launches from here yet.

export const MAX_PROJECTS = 10

const ABSOLUTE = /^(?:[a-z]:[\\/]|\\\\|\/)/i
const windowsPath = (path) => /^(?:[a-z]:|\\\\)/i.test(path)
const trimmed = (path) => path.replace(/[\\/]+$/, '')

/** A drive root, `/`, or somebody's home folder. */
export function isRootOrHome(path) {
  const bare = trimmed(path).replace(/\\/g, '/')
  return bare === '' || /^[a-z]:$/i.test(bare) || bare === '/root'
    || /^(?:[a-z]:)?\/users\/[^/]+$/i.test(bare) || /^\/home\/[^/]+$/.test(bare)
}

// Windows paths differ by case and separator without naming another folder.
const sameKey = (path) => (windowsPath(path) ? trimmed(path).replace(/\\/g, '/').toLowerCase() : trimmed(path))

export function rememberProject(list, path) {
  if (typeof path !== 'string' || !ABSOLUTE.test(path) || isRootOrHome(path)) return list
  return [path, ...list.filter((each) => sameKey(each) !== sameKey(path))].slice(0, MAX_PROJECTS)
}
