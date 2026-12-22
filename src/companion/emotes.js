// What makes the companion react. One table from an event to an emote and a
// cue, and one hub every companion on screen listens to; any part of the
// console may call companionEmote(event).

export const EVENT_EMOTES = Object.freeze({
  'look-chosen': { emote: 'proud', cue: 'pop' },
  'chat-started': { emote: 'happy', cue: 'send' },
  'file-sent': { emote: 'happy', cue: 'send' },
  'file-taken': { emote: 'happy' },
  'file-ready': { emote: 'happy' },
  'nothing-waiting': { emote: 'annoyed', cue: 'failed' },
  muted: { emote: 'annoyed' },
  unmuted: { emote: 'happy', cue: 'tick' },
  'desktop-unsupported': { emote: 'annoyed', cue: 'failed' },
  'update-announced': { emote: 'surprised', cue: 'peek' },
  'bot-message': { emote: 'happy', cue: 'pop', gap: 4000 },
  'desktop-installed': { emote: 'happy', cue: 'pop', duration: 0.6 },
  'desktop-finished': { emote: 'happy', duration: 1.2 },
  'desktop-alert': { emote: 'surprised' },
})

export function createEmoteHub({ clock = () => Date.now(), cue = () => {}, forward = null, away = () => false } = {}) {
  const engines = new Set()
  const last = new Map()
  return {
    attach(engine) {
      engines.add(engine)
      return () => engines.delete(engine)
    },
    /** Answers whether the event was taken. */
    emote(event) {
      const row = Object.hasOwn(EVENT_EMOTES, event) ? EVENT_EMOTES[event] : null
      if (!row) return false
      const now = clock()
      if (row.gap && now - (last.get(event) ?? Number.NEGATIVE_INFINITY) < row.gap) return false
      last.set(event, now)
      if (row.cue) cue(row.cue)
      for (const engine of engines) engine.triggerEmote(row.emote, row.duration)
      // While the companion is out on the desktop it hears the event too.
      if (forward && away()) forward(event)
      return true
    },
  }
}
