// Keyboard commands don't supply an event target. In that case look inside
// this composer, including its compact controls, never another split pane.
export function composerOpener(root, menu, clicked = null) {
  if (clicked) return clicked
  if (!root) return null
  const fallback = menu === 'model' ? '.nc-compact-model' : '.nc-compact-options'
  for (const selector of [`[data-picker="${menu}"]`, fallback]) {
    for (const button of root.querySelectorAll(selector)) {
      if (!button.disabled && button.getClientRects().length > 0) return button
    }
  }
  return null
}
