// Voice models as plugins need them: which screen answers "no model yet", and
// the offer to move the server Dictation used to keep for itself.

/** The first model of this kind on a connection that can be used now. */
export function voiceModelOf(connection, kind) {
  if (!connection || connection.enabled === false || connection.last_check?.ok === false) return null
  return connection.models?.find((model) => model.type === kind) ?? null
}

/**
 * Whether the way out is connecting a server. With a voice model already here,
 * or Dictation's old server waiting to move, the Voice page itself has it.
 */
export async function needsVoiceServer(api, kind, connectionsFor) {
  try {
    const connections = await connectionsFor(null)
    if (connections.some((connection) => voiceModelOf(connection, kind))) return false
  } catch {
    // The page says what went wrong with its list.
    return false
  }
  if (kind !== 'speech_to_text') return true
  // An older RMA has no such route, and another machine never offers a move.
  const offers = await api.voiceMoves().then((answer) => answer?.offers, () => null)
  return !offers?.length
}

/**
 * Uses a server that was just connected for the kind a plugin asked for, when
 * nothing is chosen yet. Answers whether it did.
 */
export async function adoptVoice(api, kind, connection) {
  const model = voiceModelOf(connection, kind)
  if (!model) return false
  const defaults = await api.modelDefaults()
  if (defaults?.[kind]) return false
  await api.setModelDefault(kind, { connection_id: connection.id, model: model.id })
  return true
}

/**
 * The Apps window as a plugin's `ui.connectModels` opens it. `need` is
 * { kind, connect }; anything else opens it as usual.
 */
export function voiceWindow(need, { api, refreshConnections }) {
  if (!need?.kind) return {}
  return {
    initialTab: 'voice',
    initialConnect: need.connect === true,
    onConnected: async (connection) => {
      try {
        // The defaults on screen are read again with the list.
        if (await adoptVoice(api, need.kind, connection)) await refreshConnections()
      } catch {
        // The connection is saved. Its model can still be chosen by hand.
      }
    },
  }
}

/** The words of one offer to share the voice server a plugin kept for itself. */
export function moveWords(offer, pluginName) {
  return {
    title: `${pluginName} has a voice server of its own`,
    detail: `It uses ${offer.model} at ${offer.address}. Move it here and other plugins you let use speech can use the server${offer.has_key ? ' and its key' : ''} too. ${pluginName} keeps working as it does now.`,
    done: `${pluginName} now uses ${offer.model} from this page.`,
  }
}
