// When the composer folds its pickers behind the options button.
//
// The full row (add, App, model, effort, permission, send) needs about 520 px
// of composer. Below a 600 px view it no longer fits: the App label crushes to
// an ellipsis and the model picker to a bare caret. The view is measured, not
// the window, because a tablet-width browser with the sidebar open leaves a
// narrow view inside a wide window.
export const COMPACT_COMPOSER_VIEW_WIDTH = 600

// A chat's pickers have a row of their own too, and a long model name gives way
// first, so they fit until the view is about this narrow. A split folds them
// whatever its width: there the whole composer is one row.
export const COMPACT_CHAT_VIEW_WIDTH = 560

// The narrowest chat that can hold its changes beside it: 480 px of them, and
// a composer that keeps its whole row.
export const CHANGES_VIEW_WIDTH = 1040

// The narrowest chat that can hold the workers island beside its text.
export const WORKERS_VIEW_WIDTH = 640

/** `viewWidth` is 0 until the view has been measured, which is not narrow. */
export function composerIsCompact(viewWidth, narrowWindow, limit = COMPACT_COMPOSER_VIEW_WIDTH) {
  return Boolean(narrowWindow) || (viewWidth > 0 && viewWidth < limit)
}

/**
 * Whether the message needs a row of its own above the controls. Once it does,
 * it keeps that row until the field is empty.
 */
export function growsTall({ text, tall, height, line }) {
  if (!text) return false
  return tall || height > line * 1.5
}
