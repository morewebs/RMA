// Views that are gone, and the one that took each one's place. Links, the
// stored history and saved sidebar shortcuts can still name them.
const MOVED = { feed: 'board' }

export const currentView = (id) => (Object.hasOwn(MOVED, id) ? MOVED[id] : id)
