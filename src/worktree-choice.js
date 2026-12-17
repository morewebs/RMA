// Whether New chat starts a chat in a new git worktree of its folder. A
// console-side preference, remembered per device like the other New chat
// defaults: it preselects the switch and never forces a worktree, which the
// daemon makes only for a folder that is in a git repository.

const KEY = 'rma-new-chat-worktree'

export function loadWorktreeChoice() {
  try {
    return localStorage.getItem(KEY) === 'on'
  } catch {
    return false
  }
}

/** Remember the choice and return it, so a state setter can pass it on. */
export function saveWorktreeChoice(on) {
  const value = Boolean(on)
  try {
    localStorage.setItem(KEY, value ? 'on' : 'off')
  } catch {
    /* storage unavailable: the choice lasts for this window only */
  }
  return value
}
