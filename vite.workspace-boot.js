import { readFileSync } from 'node:fs'

export function workspaceBoot() {
  return {
    name: 'workspace-boot',
    transformIndexHtml: {
      order: 'pre',
      handler(html) {
        if (!html.includes('<!-- workspace-first-paint -->')) return html
        const markup = readFileSync(new URL('./src/workspace-boot.html', import.meta.url), 'utf8')
        return html.replace('<!-- workspace-first-paint -->', () => markup)
      },
    },
  }
}
