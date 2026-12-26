// The name of the project a New chat page showed last. A page that opens in the
// same project can say its name before the computer has sent its projects. The
// startup screen reads it too (public/appearance-boot.js).

const KEY = 'openremote-new-chat-project'

export function createLastProject(storage) {
  const read = () => {
    try {
      const kept = JSON.parse(storage().getItem(KEY))
      return typeof kept?.id === 'string' && typeof kept.name === 'string' && kept.name ? kept : null
    } catch { return null }
  }
  return {
    /** The name last seen for this project, or null when another one was shown last. */
    nameOf(id) {
      const kept = read()
      return id && kept?.id === id ? kept.name : null
    },
    remember({ id, name }) {
      const kept = read()
      if (kept?.id === id && kept.name === name) return
      try { storage().setItem(KEY, JSON.stringify({ id, name })) } catch { /* storage unavailable */ }
    },
  }
}

export const lastProject = createLastProject(() => localStorage)
