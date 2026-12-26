// Pictures sent in the preview, kept so a chat can show them again, and the
// long reply `demo reply` streams, for reading back and copying.
import { createHash, randomUUID } from 'node:crypto'

const CODE = 'const spacing = [4, 8, 12, 16]\n\nexport function gap(step) {\n  if (step < 0 || step >= spacing.length) throw new Error(`No step ${step}`)\n  return `${spacing[step]}px`\n}'
const LONG = 'npm run build -- --mode production --base /preview/ --outDir dist/preview --emptyOutDir --sourcemap hidden --logLevel warn'

const parts = (index) => [
  `## Part ${index}\n\nThe header keeps one line of controls. **Spacing** comes from the scale below, and the \`gap\` helper is the only way to read it.\n\n`,
  `\`\`\`js\n${CODE}\n\`\`\`\n\n`,
  '- The title never wraps.\n- The menu stays at the end.\n- A narrow pane drops the project name first.\n\n',
  `Build it like this:\n\n\`\`\`sh\n${LONG}\n\`\`\`\n\n`,
]

export function createMockReplies() {
  const pictures = new Map()
  return {
    reset: () => pictures.clear(),
    /// What the message keeps of the pictures sent with it.
    keep: (attachments = []) => attachments.filter((item) => item.kind === 'image' && item.data).map(({ mime, data }) => {
      const blob = createHash('sha256').update(data).digest('hex')
      pictures.set(blob, { mime, bytes: Buffer.from(data, 'base64') })
      return { blob, mime }
    }),
    /// Answers `/blobs/<sha>`, or says it has nothing to say.
    handle(path, res) {
      const sha = /^(?:\/sessions\/[^/]+)?\/blobs\/([0-9a-f]+)$/.exec(path)?.[1]
      if (!sha) return false
      const picture = pictures.get(sha)
      res.writeHead(picture ? 200 : 404, { 'Content-Type': picture?.mime ?? 'text/plain' })
      res.end(picture?.bytes)
      return true
    },
    /// `demo reply 3`: the events of one reply of that many parts.
    script(text, turn) {
      const asked = /^demo reply(?: (\d+))?/i.exec(text ?? '')
      if (!asked) return null
      const written = Array.from({ length: Math.min(Number(asked[1] ?? 2), 20) }, (_, i) => parts(i + 1)).flat()
      return [
        ...written.map((words) => ({ type: 'message.delta', turn, text: words })),
        { type: 'message.added', message: { id: randomUUID(), role: 'assistant', text: written.join('').trim(), turn } },
      ]
    },
  }
}
