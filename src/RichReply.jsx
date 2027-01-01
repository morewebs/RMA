// A settled reply with everything it points at: the pictures and files it
// names as cards in their place, file references that open a preview, and web
// links that read as citations, with the list of sources under the reply.
// The words themselves are markdown.js's; this fills the places it leaves.

import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { webLinkTarget } from './platform.js'
import { CaretRight } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'
import { renderMarkdown } from './markdown.js'
import { copyCode } from './ReplyTools.jsx'
import { TRAIL_WORDS, pathOf, trailOf, trailsOf } from './chat-sources.js'
import { fileAddress } from './chat-shown.js'
import { openChatFiles } from './features/files/open-files.js'
import { isNativeChatId } from './state/native-chats.js'
import { FilePreview, MediaEntries, WebPicture, useChatApi } from './chat-media.jsx'
import LinkCard, { useLinkHover } from './link-card.jsx'

export default function RichReply({ item, chat, className }) {
  const { text, media, id } = item
  const body = useRef(null)
  const [groups, setGroups] = useState([])
  const [file, setFile] = useState(null)
  const hover = useLinkHover(body)
  const { api } = useChatApi(chat)
  // A chat begun outside RMA has no folder the daemon serves files from.
  const files = Boolean(chat.workspace) && !isNativeChatId(chat.id)
  const { html, sources } = useMemo(() => {
    const cited = []
    return { html: renderMarkdown(text, { copy: true, pictures: true, media, files, sources: cited }), sources: cited }
  }, [text, media, files])
  useLayoutEffect(() => {
    setGroups(groupSlots(body.current))
  }, [html])

  // In the chat's folder, beside the messages; alone where it has no file manager.
  const openFile = (address) => {
    const { path, line } = fileAddress(address)
    const alone = () => setFile(address)
    if (!openChatFiles(chat.id, path, line, alone)) alone()
  }

  const onClick = (event) => {
    // HTML runs only after a click, in FilePreview's sandbox on the chat's
    // device. The regular file action would open the source in the editor.
    const visualization = event.target.closest?.('[data-visualization]')
    if (visualization) {
      setFile(visualization.dataset.visualization)
      return
    }
    const reference = event.target.closest?.('[data-file]')
    if (reference) {
      openFile(reference.dataset.file)
      return
    }
    // A tap on a source's number says what the source is; the words go there.
    const mark = event.target.closest?.('.md-cite')
    if (mark && hover.touched()) {
      event.preventDefault()
      hover.show(mark.closest('a'))
      return
    }
    void copyCode(event)
  }
  const onKeyDown = (event) => {
    if ((event.key !== 'Enter' && event.key !== ' ') || !event.target.dataset?.file) return
    event.preventDefault()
    openFile(event.target.dataset.file)
  }

  return (
    <>
      <p ref={body} className={className} data-search-message={id} tabIndex={-1} onClick={onClick} onKeyDown={onKeyDown} {...hover.on}
        dangerouslySetInnerHTML={{ __html: html }} />
      {groups.map(({ slots }, i) => createPortal(
        slots[0].dataset.picture != null
          ? <WebPicture url={slots[0].dataset.picture} alt={slots[0].dataset.alt} chat={chat} />
          : <MediaEntries items={slots.map((slot) => media?.[Number(slot.dataset.media)]).filter(Boolean)} chat={chat} />,
        slots[0],
        `slot-${i}`,
      ))}
      {sources.length > 0 && <Sources sources={sources} item={item} chat={chat} />}
      {hover.link && (
        <LinkCard key={hover.link.href} hover={hover} api={api} chat={chat} trail={trailOf(chat.timeline, id, hover.link.href)} />
      )}
      {file && <FilePreview address={file} chat={chat} onClose={() => setFile(null)} />}
    </>
  )
}

/** The places a reply leaves for its files, neighbours drawn as one: the
 *  first of a run takes them all, the others give up their room. */
function groupSlots(body) {
  const groups = []
  let last = null
  for (const slot of body.querySelectorAll('[data-media], [data-picture]')) {
    const kept = slot.dataset.media != null
    const joins = kept && last && touches(last, slot)
    if (joins) groups.at(-1).slots.push(slot)
    else groups.push({ slots: [slot] })
    last = kept ? slot : null
  }
  for (const { slots } of groups) {
    for (const slot of slots.slice(1)) {
      slot.hidden = true
      // A paragraph that held nothing else gives up its room too.
      const around = slot.closest('p')
      if (around && !around.textContent.trim() && !around.querySelector('.md-media:not([hidden])')) around.hidden = true
    }
  }
  return groups
}

/** Whether nothing but space stands between two places. Each cell of a table
 *  and each point of a list keeps its own. */
function touches(before, after) {
  if (before.closest('td, th, li') !== after.closest('td, th, li')) return false
  const between = document.createRange()
  between.setStartAfter(before)
  between.setEndBefore(after)
  return !between.toString().trim() && !between.cloneContents().querySelector('button, .katex, hr, table, pre')
}

/** The pages a reply cites, and what the chat's record shows of each. */
function Sources({ sources, item, chat }) {
  const [open, setOpen] = useState(false)
  const first = chat.timeline?.[0]?.id
  // The steps before a settled reply are settled too, so the marks change
  // only when older history is loaded.
  const rows = useMemo(
    () => {
      const trails = trailsOf(chat.timeline, item.id, sources.map((source) => source.url))
      return sources.map((source, i) => ({ ...source, trail: trails[i] }))
    },
    [sources, item.id, first],
  )
  const sites = [...new Set(rows.map((row) => row.site))].join(', ')
  return (
    <section className="cm-sources" aria-label="Sources">
      <button type="button" className="cm-sources-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span>{rows.length === 1 ? 'Source' : 'Sources'}</span>
        <span className="cm-sources-sites" dir="ltr">{sites}</span>
        <CaretRight size={12} aria-hidden="true" />
      </button>
      <MotionFold open={open}>
        <ol className="cm-sources-list">
          {rows.map((row) => (
            <li key={row.number}>
              <span className="cm-sources-number">{row.number}</span>
              <a className="pv" href={row.url} target={webLinkTarget} rel="noopener noreferrer" title={row.url}>
                <strong>{row.site}</strong>
                <span dir="ltr">{pathOf(row.url)}</span>
              </a>
              {row.trail && <span className="cm-quiet" data-trail={row.trail}>{TRAIL_WORDS[row.trail]}</span>}
            </li>
          ))}
        </ol>
      </MotionFold>
    </section>
  )
}
