import { ConsoleContext } from '../src/state/console.jsx'
import { WorkTiles } from '../src/chat-media.jsx'
import { AttachmentChips } from '../src/ComposerAttachments.jsx'
import { addAttachment } from '../src/attachments.js'
import RichReply from '../src/RichReply.jsx'

const picture = (width) => `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="180"><rect width="100%" height="100%" fill="green"/></svg>`
const api = { blob: async (id) => new Blob([picture(id === '1' ? 320 : 90)], { type: 'image/svg+xml' }) }
const images = Array.from({ length: 13 }, (_, i) => ({ blob: String(i), mime: 'image/png', name: 'Shot ' + (i + 1) }))
const chat = { id: 'preview', timeline: [] }
const reply = { id: 'link', text: '[Example](https://example.org/page?q=1#section)' }
if (location.hash === '#fixture-media') {
  addAttachment({ kind: 'image', name: 'Draft', dataUrl: 'data:image/svg+xml,' + encodeURIComponent(picture(90)) }, 'fixture')
}

export default function ChatPreviewFixture() {
  return (
    <ConsoleContext.Provider value={{ apiFor: () => api }}>
      <main style={{ maxWidth: 540 }}>
        <RichReply item={reply} chat={chat} className="cv-agent" />
        <AttachmentChips composerKey="fixture" />
        <WorkTiles items={[{ kind: 'tool', images }]} chat={chat} />
      </main>
    </ConsoleContext.Provider>
  )
}
