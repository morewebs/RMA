// Puts the startup screen (src/workspace-boot.html) into both entry pages. Its
// icons are drawn here from the app's own icon set, and its tool rows from the
// sidebar's own list, so neither can drift from what replaces them.
import { readFileSync } from 'node:fs'

const from = (path) => import(new URL(path, import.meta.url).href)
const file = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

async function markup(web) {
  const [icons, { createElement }, { renderToStaticMarkup }, { SHORTCUTS }, { TOOL_ICONS }, { FEATURES }] = await Promise.all([
    import('@phosphor-icons/react'), import('react'), import('react-dom/server'),
    from('./src/sidebar-tools.js'), from('./src/sidebar-tool-icons.js'), from('./src/features/views.js'),
  ])
  const draw = (Icon, weight, size = 18) => renderToStaticMarkup(createElement(Icon, { size, weight, 'aria-hidden': true }))
  const glyph = (id) => TOOL_ICONS[id] ?? icons[FEATURES.byId.get(id)?.icon] ?? icons.PuzzlePiece
  const tools = Object.entries(SHORTCUTS).map(([id, label]) =>
    // The web console names this row after the machine it shows.
    `<div class="startup-row startup-tool-row" data-tool="${id}">${draw(glyph(id))}<span>${id === 'machines' && web ? 'All devices' : label.replaceAll('&', '&amp;')}</span></div>`).join('\n          ')
  return file('./src/workspace-boot.html')
    .replace('{{tools}}', () => tools)
    .replaceAll('{{starting}}', web ? 'Opening RMA' : 'Starting RMA')
    .replace(/\{\{icon (\w+)(?: (\w+))?\}\}/g, (_, name, weight) => {
      if (!icons[name]) throw new Error(`The startup screen names an icon that does not exist: ${name}`)
      return draw(icons[name], weight)
    })
}

export function workspaceBoot() {
  return {
    name: 'workspace-boot',
    transformIndexHtml: {
      order: 'pre',
      async handler(html) {
        if (!html.includes('<!-- workspace-first-paint -->')) return html
        const drawn = await markup(html.includes('data-app="web"'))
        return html.replace('<!-- workspace-first-paint -->', () => drawn)
      },
    },
  }
}
