// Whether a bot can be kept to its folder. The daemon says it for each App on
// the bot's computer (`honors.folder_limit`), refuses to start a limited bot
// anywhere else, and tests the limit on every start.

export const FOLDER_LIMIT = 'Keep it to its folder'
export const FOLDER_LIMIT_DETAIL = "Commands and file edits can change files only in the folder it works in. Commands get no internet, and web search, Git commits, plugins and the browser are off. Commands run without asking; RMA's own tools may still ask. It can still read other files, and files it writes can run later, when you or another program use them."

/** The limit of one bot: whether it is `on`, whether to `offer` it here, the
 * line under the switch, and whether the bot `stops` because of it. */
export function folderLimit(config, app, appName, server = false) {
  const on = config?.isolated_computer === true
  const said = app?.honors?.folder_limit
  const offer = said === true && !server
  const stops = on && said === false && !server
  let detail = FOLDER_LIMIT_DETAIL
  if (server) detail = "An agent on a server can't be kept to a folder. Turn this off."
  else if (stops) detail = `This bot won't run: ${appName} can't be kept to a folder. Choose Codex for it, or turn this off.`
  // An older RMA, or an App whose row has not come, has said nothing.
  else if (!offer) detail = 'Update RMA on the computer this bot runs on to use this.'
  return { on, offer, stops, detail }
}

/** What to tell the owner of a bot whose switch was on before it did anything:
 * null once they have chosen, or where RMA on the bot's computer has no limit. */
export function limitNotice(config, app, appName, server = false, inGroup = false) {
  if (config?.isolated_computer !== true || config.folder_limit_answered) return null
  const said = app?.honors?.folder_limit
  if (typeof said !== 'boolean') return null
  const before = '"Run commands only in its own folder" was on for this bot, but did nothing. Now it works.'
  const group = inGroup ? ' The whole group is limited too, and runs only on Codex.' : ''
  const runner = server ? 'An agent on a server' : appName
  return said && !server
    ? { title: `${config.name} is now kept to its folder`, copy: `${before} The bot can change files only in its folder, and has no internet, web search, Git commits, plugins or browser.${group}` }
    : { title: `${config.name} won't run for now`, copy: `${before} ${runner} can't be kept to a folder, so the bot won't run until you turn this off or choose Codex for it.` }
}

/** The one line a group shows about its limit: one limited bot limits all. */
export function groupLimit(members) {
  const names = (members ?? []).filter(({ config }) => config?.isolated_computer === true).map(({ config }) => config.name)
  if (!names.length) return null
  const who = names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
  return `${who} ${names.length === 1 ? 'is' : 'are'} kept to ${names.length === 1 ? 'its' : 'their'} folder, so this whole group is, and it runs only on Codex. To change that, open ${names.length === 1 ? names[0] : 'each of them'} and choose Works in.`
}
