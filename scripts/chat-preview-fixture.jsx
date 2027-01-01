import { ConsoleContext } from '../src/state/console.jsx'
import { WorkTiles } from '../src/chat-media.jsx'
import { AttachmentChips } from '../src/ComposerAttachments.jsx'
import { addAttachment } from '../src/attachments.js'
import RichReply from '../src/RichReply.jsx'

const picture = '<svg xmlns="http://www.w3.org/2000/svg" width="90" height="180"><rect width="90" height="180" fill="green"/></svg>'
const api = { blob: async () => new Blob([picture], { type: 'image/svg+xml' }) }
const images = Array.from({ length: 13 }, (_, i) => ({ blob: String(i), mime: 'image/png', name: 'Shot ' + (i + 1) }))
const chat = { id: 'preview', timeline: [] }
const reply = { id: 'link', text: '[Example](https://example.org/page?q=1#section)' }
if (location.hash === '#fixture-media') {
  addAttachment({ kind: 'image', name: 'Draft', dataUrl: 'data:image/svg+xml,' + encodeURIComponent(picture) }, 'fixture')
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
