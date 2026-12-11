// Keyboard commands don't supply an event target. In that case look inside
// this composer, including its compact controls, never another split pane.
export function composerOpener(root, menu, clicked = null) {
  if (clicked) return clicked
  if (!root) return null
  for (const selector of [`[data-picker="${menu}"]`, '.nc-compact-options']) {
    for (const button of root.querySelectorAll(selector)) {
      if (!button.disabled && button.getClientRects().length > 0) return button
    }
  }
  return null
}
