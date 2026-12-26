// Where the cards go. A page keeps its title and its main action at the top,
// and a chat keeps its message box at the bottom, so the cards take neither:
// they stand on the end of the open sidebar, or above the message box when no
// sidebar is on screen.

export const TOAST_WIDTH = 360
const GAP = 8
const EDGE = 16

/**
 * `list` is the sidebar's list and `boxes` the message boxes, as rectangles;
 * either may be missing. Answers the stack's place in CSS pixels, with
 * `bottom` counted from the viewport's bottom edge.
 */
export function toastPlace({ width, height, list, boxes = [] }) {
  if (list && list.width >= 200 && list.left >= 0 && list.right <= width && list.bottom > 200) {
    return { left: list.left + GAP, width: Math.min(TOAST_WIDTH, list.width - GAP * 2), bottom: Math.max(GAP, height - list.bottom + GAP) }
  }
  const wide = Math.min(TOAST_WIDTH, width - EDGE * 2)
  const left = width - EDGE - wide
  // A box in the middle of the page, as on New chat, leaves room below it.
  const under = boxes.filter((box) => box.width > 0 && box.height > 0
    && box.right > left && box.left < left + wide && height - box.bottom < 160 && box.top < height)
  const top = Math.min(height, ...under.map((box) => box.top))
  return { left, width: wide, bottom: Math.max(EDGE, height - top + GAP) }
}
