// When the composer folds its pickers behind the options button.
//
// The full row (add, App, model, effort, permission, send) needs about 520 px
// of composer. Below a 600 px view it no longer fits: the App label crushes to
// an ellipsis and the model picker to a bare caret. The view is measured, not
// the window, because a tablet-width browser with the sidebar open leaves a
// narrow view inside a wide window.
export const COMPACT_COMPOSER_VIEW_WIDTH = 600

/** `viewWidth` is 0 until the view has been measured, which is not narrow. */
export function composerIsCompact(viewWidth, narrowWindow) {
  return Boolean(narrowWindow) || (viewWidth > 0 && viewWidth < COMPACT_COMPOSER_VIEW_WIDTH)
}
