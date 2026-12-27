// Whether a bot can be kept to its folder. The daemon says it for each App on
// the bot's computer (`honors.folder_limit`), refuses to start a limited bot
// anywhere else, and tests the limit on every start.

export const FOLDER_LIMIT = 'Keep it to its folder'
export const FOLDER_LIMIT_DETAIL = "Commands and file edits can change files only in the folder it works in. They get no internet and can't make Git commits. It works without asking, and without plugins or the browser. It can still read other files."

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
