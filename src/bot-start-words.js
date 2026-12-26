// The / words the first message to a bot can carry: the ones that set what
// the pickers under it set. Every other word of RMA's needs a chat, or a
// screen this box is not. Pure: tested without a DOM.

import { pickModel } from './bot-run.js'
import { PERMISSION_MODES } from './bots.js'
import { ownCommands, takeCommands } from './composer-menus.js'
import { typedEffort } from './effort-picker.js'
import { typedModel } from './models/model-sections.js'

export const START_WORDS = ['model', 'effort', 'permissions']

/// What an App's own list can add to them: /models is /model here.
export const startWords = (appCommands = []) => [
  ...ownCommands({ inChat: false }), ...appCommands,
].filter((c) => START_WORDS.includes(c.action ?? c.name))

/// A message without those words, and what they change in the bot's run, or
/// null. A word that names nothing here throws, before a chat is made.
export function startMessage(text, { config, run, items, appCommands = [] }) {
  const taken = takeCommands(text, startWords(appCommands))
  let change = null
  for (const { action, name, arg } of taken.run) {
    const word = action ?? name
    // Named without a value it changes nothing.
    if (!arg && !(word === 'effort' && !run.efforts.length)) continue
    if (word === 'model') {
      const typed = typedModel({ items, connections: run.connections, source: run.source, word: arg, app: run.appId, appName: run.appName, sharing: run.sharing })
      if (typed.problem) throw new Error(typed.problem)
      change = { ...change, ...pickModel(typed, { effort: change?.effort ?? config.effort, models: run.models }) }
    } else if (word === 'effort') {
      change = { ...change, effort: typedEffort(arg, run.efforts, run.modelName) }
    } else {
      const mode = PERMISSION_MODES.find((each) => [each.id, each.label].some((said) => said.toLowerCase() === arg.toLowerCase()))
      if (!mode) throw new Error(`There is no permission called ${arg}.`)
      change = { ...change, permission_mode: mode.id }
    }
  }
  return { text: taken.text, change }
}
