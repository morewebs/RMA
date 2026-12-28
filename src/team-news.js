// Which teams have a chat you have not seen in their list yet. Kept on this
// device, per account: the newest share each team's Chats tab has shown.

const key = (accountId) => `openremote.teams.chats.${accountId}`

export function seenChats(accountId) {
  try {
    const seen = JSON.parse(localStorage.getItem(key(accountId)))
    return seen && typeof seen === 'object' && !Array.isArray(seen) ? seen : {}
  } catch {
    return {}
  }
}

/** The ids of the teams with a chat shared since. `shared_at` is the newest one made by somebody else. */
export const teamsWithNews = (teams, seen) =>
  teams.filter((team) => Number.isFinite(team.shared_at) && team.shared_at > (Number(seen[team.id]) || 0)).map(({ id }) => id)

/** The team's list was on screen. Answers what is seen now, or null when nothing changed. */
export function sawChats(accountId, team, seen) {
  if (!Number.isFinite(team?.shared_at) || team.shared_at <= (Number(seen[team.id]) || 0)) return null
  const next = { ...seen, [team.id]: team.shared_at }
  try {
    localStorage.setItem(key(accountId), JSON.stringify(next))
  } catch {
    // It still holds for this window.
  }
  return next
}
