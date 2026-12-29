// What a chat offers, in one list: its "..." button, a right-click on it, its
// row in the sidebar, a separate window and a conversation in Bots all draw
// this one. A place that cannot do something leaves it out, and adds its own
// rows (Split, Pin) around the list, never in it.

const GROUPS = [
  [
    ['popout', 'Open in new window'],
    ['rename', 'Rename'],
    ['new-title', 'Regenerate title'],
    ['move', 'Move to project'],
    ['sync', 'Move to Cloud'],
    ['leave', 'Move to another machine'],
    ['refresh', 'Refresh chat'],
    ['revert', 'Revert turn'],
  ],
  [
    ['copy-clean', 'Copy conversation'],
    ['copy', 'Copy with tool output'],
    ['copy-title', 'Copy title'],
    ['context', 'Context'],
    ['details', 'Details'],
    ['account', 'Manage App account'],
  ],
  [
    ['share', 'Share with team'],
    ['archive', 'Archive'],
    ['delete', 'Delete chat'],
  ],
]

/**
 * The list for `actions`: `{ [id]: { onSelect, ...row } }`. An id that is
 * missing or falsy is not offered; a row may bring its own label.
 */
export function chatMenu(actions) {
  const groups = GROUPS
    .map((group) => group.filter(([id]) => actions[id]).map(([id, label]) => ({
      id, label, ...(id === 'delete' ? { danger: true } : null), ...actions[id],
    })))
    .filter((group) => group.length)
  return groups.flatMap((group, i) => (i ? [{ divider: true }, ...group] : group))
}

/** Asking the App for a new title, once at a time. */
export const newTitleRow = (writing, onSelect) =>
  (writing ? { label: 'Writing a title…', disabled: true, onSelect } : { onSelect })

/** Rows a place adds before and after the list, with a line between them. */
export const aroundMenu = (before, list, after = []) =>
  [before, list, after].filter((rows) => rows.length).flatMap((rows, i) => (i ? [{ divider: true }, ...rows] : rows))
