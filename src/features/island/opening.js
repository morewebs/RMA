// Which card an island takes as it opens. Pure.

/**
 * `opening` is what the chats alone ask for, `dragging` a file over the island
 * now, `holding` a taken file still waiting to be used. A request that waits is
 * never put behind a file that was only left there.
 */
export function viewOnOpen({ opening, dragging = false, holding = false }) {
  if (dragging) return 'drop'
  if (opening === 'request') return opening
  return holding ? 'drop' : opening
}
