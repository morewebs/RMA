// Keyboard commands don't supply an event target. In that case look inside
// this composer, never another split pane.
export function composerOpener(root, menu, clicked = null) {
  if (clicked) return clicked
  if (!root) return null
  for (const button of root.querySelectorAll(`[data-picker="${menu}"]`)) {
    if (!button.disabled && button.getClientRects().length > 0) return button
  }
  return null
}
