// Where each open New chat page stands: its computer and project. A page on
// screen keeps its record and takes it away when it closes, so a record found
// while opening was left by a reload, and the page goes on where it was. The
// draft holds the same once there is one (draft-choices.js); this is for a page
// with no words in it yet.

const KEY = 'openremote-new-chat-places'
const word = (value) => (typeof value === 'string' && value ? value : null)

export function createKeptPlaces(storage) {
  const all = () => {
    try {
      const kept = JSON.parse(storage().getItem(KEY))
      return kept && typeof kept === 'object' && !Array.isArray(kept) ? kept : {}
    } catch { return {} }
  }
  const store = (kept) => {
    try { storage().setItem(KEY, JSON.stringify(kept)) } catch { /* storage unavailable */ }
  }
  return {
    /** The place a reload left for this composer, in the shape of chatOrigin's answer, or null. */
    read(composer) {
      const place = all()[composer]
      return place && typeof place === 'object'
        ? { target: word(place.target), projectId: word(place.projectId), workspace: word(place.workspace) } : null
    },
    keep(composer, place) { store({ ...all(), [composer]: place }) },
    drop(composer) {
      const { [composer]: _gone, ...rest } = all()
      store(rest)
    },
  }
}

export const keptPlaces = createKeptPlaces(() => sessionStorage)
