// The machine a chat was last started on, so the next new chat opens there.
// Null is this computer. Its name is kept too: the page can say it before the
// account's machines are known.

const KEY = 'openremote-new-chat-machine'

export function createLastMachine(storage) {
  return {
    read() {
      try {
        const kept = JSON.parse(storage().getItem(KEY))
        return typeof kept?.id === 'string' && kept.id && typeof kept.name === 'string' ? { id: kept.id, name: kept.name } : null
      } catch { return null }
    },
    /** `machine` is `{ id, name }`, or null for this computer. */
    remember(machine) {
      try {
        if (machine?.id) storage().setItem(KEY, JSON.stringify({ id: machine.id, name: machine.name ?? '' }))
        else storage().removeItem(KEY)
      } catch { /* storage unavailable */ }
    },
  }
}

/**
 * What to do with the remembered machine: open on it, or not. Before the
 * account's machines are known it is trusted; after that it must be there and
 * online, because a chat that cannot start is a worse start than this computer.
 */
export function openOnLast(last, { answered, machines }) {
  if (!last) return null
  if (!answered) return last
  return machines.some((machine) => machine.id === last.id && machine.online) ? last : null
}

export const lastMachine = createLastMachine(() => localStorage)
