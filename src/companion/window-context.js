// The words for a window the companion was dropped on: the chip over a new
// chat's field and the block sent with it. Text only. Reading the window itself
// is the shell's work and is not built yet.

const clean = (value) => String(value ?? '').replace(/\s+/g, ' ').trim()

export function contextChip({ appName, title, url } = {}) {
  const app = clean(appName)
  const name = clean(title)
  const line = app && name ? `${app}: ${name}` : app || name
  return line ? { line, url: clean(url) || null } : null
}

export function contextBlock(context) {
  const app = clean(context?.appName)
  const name = clean(context?.title)
  const url = clean(context?.url)
  const head = [app, name].filter(Boolean).join(' - ')
  if (!head) return ''
  return `Window: ${head}${url ? ` (${url})` : ''}`
}
