import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { Camera, ChatCircle, CircleDashed, ImageSquare, Paperclip, Clipboard, At, GitDiff, GitPullRequest, Globe, PuzzlePiece, CaretRight, Plus, Selection, CursorClick } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { composerActions } from './composer-actions.js'
import { changesDocument, changesHint, readWork, readWorkItem } from './composer-context.js'
import { isMobile } from './platform.js'
import { PluginGlyph } from './plugin-icons.jsx'
import { getState, subscribe, call } from './browser-store.js'
import { browserContextActions, collectBrowserContext } from './browser-composer-actions.js'
import { requestBrowser } from './browser-placement.js'
import { composerTarget } from './composer-insert.js'
import { takeContext } from './document-input.js'
import { sharedWith, tellDaemon } from './browser-share.js'
import { errorCopy } from './error-copy.js'
import { composerChatId } from './composer-scope.js'
import './composer-add.css'

const ICONS = { camera: Camera, photos: ImageSquare, files: Paperclip, clipboard: Clipboard, reference: At, browser: Globe, plugin: PuzzlePiece, region: Selection, element: CursorClick, issue: CircleDashed, pull: GitPullRequest, changes: GitDiff, chat: ChatCircle }
// What can be taken from the open page besides its words.
const BESIDE = ['screenshot', 'region', 'element']
const LISTS = {
  pages: { label: 'Another page', search: 'Search pages', empty: 'No other page is open' },
  work: { label: 'Issue or PR', search: 'Search title or number', empty: 'Nothing open matches' },
  chats: { label: 'Another chat', search: 'Search chats', empty: 'No chat matches' },
}
const hostOf = (url) => new URL(url).host

/// `work` is the project's folder in git and the machine it is on: { api,
/// folder, machine }, or null. `chats` are the other chats, latest first.
export default function ComposerAddMenu({ composerKey, takesImages, disabled, pickPhoto, pickFile, pickCamera, pasteClipboard, work = null, chats = [], onChat, onReference, onError, pluginActions = [] }) {
  const [open, setOpen] = useState(false)
  const [screen, setScreen] = useState('root')
  const [rows, setRows] = useState([])
  const [reading, setReading] = useState(false)
  const [changed, setChanged] = useState(null)
  const browser = useSyncExternalStore(subscribe, getState)
  const pages = browser.tabs.filter(t => t.native && /^https?:/i.test(t.url ?? ''))
  // The page on screen, else the one that was there last.
  const page = pages.find(t => t.key === browser.active) ?? [...pages].sort((a, b) => (b.seen ?? 0) - (a.seen ?? 0))[0] ?? null
  const trigger = useRef(null)
  // The visit to the menu an answer belongs to: a list that arrives after it
  // closed must not open anything.
  const visit = useRef(0)
  const close = useCallback(() => { visit.current++; setOpen(false); setScreen('root'); setReading(false) }, [])
  useEffect(() => { if (disabled) close() }, [disabled, close])

  const folder = work?.folder ?? null
  const machine = work?.machine ?? null
  // Some consoles hand over a new api on every render, so it starts no read.
  const api = useRef(null)
  api.current = work?.api ?? null
  useEffect(() => {
    if (!open || !folder) return undefined
    let live = true
    setChanged(null)
    api.current.folderDiff(folder, { stat: true })
      .then(answer => { if (live) setChanged(Number(answer?.files) || 0) })
      .catch(err => { if (live) setChanged([404, 405].includes(err?.status) ? 'old' : 'failed') })
    return () => { live = false }
  }, [open, folder, machine])

  const lists = {
    pages: () => pages.filter(t => t.key !== page?.key).map(t => ({ id: t.key, name: t.title || t.url, hint: hostOf(t.url), icon: 'browser', veiled: true })),
    work: () => rows,
    chats: () => chats.map(c => ({ id: c.id, name: c.title || 'untitled', icon: 'chat', veiled: true })),
  }
  const items = lists[screen]?.() ?? composerActions({
    images: takesImages, mobile: isMobile, clipboard: Boolean(navigator.clipboard?.read || navigator.clipboard?.readText),
    reference: Boolean(onReference), page, pages: pages.length, work: Boolean(work), changes: changesHint(changed),
    chats: chats.length > 0 && Boolean(onChat), pluginActions,
  })

  // Collected in the background as a chip, in the composer that asked for it.
  const take = async (pending, collect, options) => {
    const target = composerTarget(composerKey)
    close()
    if (!target) return
    try { await takeContext(composerKey, pending, collect, options?.(target)) } catch (err) { if (target.isLive()) onError?.(errorCopy(err)) }
  }
  const takePage = (tab, action) => {
    if (action === 'region' || action === 'element') {
      const target = composerTarget(composerKey)
      close()
      if (target) requestBrowser({ chatId: composerChatId(composerKey), tab: tab.key, action, target })
      return
    }
    return take({ name: tab.title || 'Web page', kind: action === 'screenshot' ? 'image' : 'document' }, () => collectBrowserContext(action, tab, call),
      target => ({ onReady: () => { if (target.isLive()) sharedWith(composerKey, tellDaemon) } }))
  }
  // Its words where the browser can read them, else its address.
  const pageWords = browser.features?.cdp ? 'text' : 'link'

  // The list opens once it is here, so nothing on screen moves while it loads.
  const openWork = async () => {
    if (reading) return
    const mine = visit.current
    setReading(true)
    const answer = await readWork(work)
    if (visit.current !== mine) return
    setReading(false)
    if (answer.rows?.length) { setRows(answer.rows); setScreen('work'); return }
    close()
    onError?.(answer.problem ?? 'This project has no open issues or pull requests.')
  }

  const choose = (id) => {
    if (disabled) return
    const selected = items.find(i => i.id === id)
    if (!selected || selected.disabled) return
    if (screen === 'pages') return takePage(pages.find(t => t.key === id), pageWords)
    if (screen === 'work') return take({ name: `${selected.item.key} ${selected.item.title}`, kind: 'document' }, () => readWorkItem(selected, work))
    if (screen === 'chats') { close(); onChat(chats.find(c => c.id === id)); return }
    if (id === 'page') return takePage(page, pageWords)
    if (id === 'work') return openWork()
    if (id === 'pages' || id === 'chats') { visit.current++; setReading(false); setScreen(id); return }
    if (id === 'changes') return take({ name: 'Uncommitted changes', kind: 'document' }, async () => changesDocument(await api.current.folderDiff(folder), folder))
    close()
    // Keep file/clipboard requests inside the user activation that chose them.
    const run = { photos: pickPhoto, files: pickFile, camera: pickCamera, clipboard: pasteClipboard, reference: onReference }[id]
    if (run) run()
    else selected.onChoose?.()
  }
  const list = LISTS[screen]
  const beside = page ? browserContextActions({ features: browser.features, images: takesImages, mobile: isMobile }).filter(a => BESIDE.includes(a.id)) : []
  return <>
    <button ref={trigger} type="button" className="nc-meta ca-attach" data-picker="add" disabled={disabled} onClick={() => (open ? close() : setOpen(true))} aria-label="Add to chat" aria-haspopup={isMobile ? 'dialog' : 'menu'} aria-expanded={open} title="Add to chat">
      <Plus size={21} />
    </button>
    {open && <PickerMenu label={list?.label ?? 'Add to chat'} presentation="actions" className={list ? 'is-list' : undefined} items={items} groups={list ? null : []} hideSearch={!list} searchPlaceholder={list?.search} empty={list?.empty} portal place="above" opener={trigger.current} onClose={close} onBack={list ? () => setScreen('root') : null} onChoose={choose}
      renderIcon={item => { const Icon = ICONS[item.icon] || PuzzlePiece; return <span className="ca-add-icon">{item.input ? <PluginGlyph name={item.input.icon} size={22} /> : <Icon size={22} weight="regular" />}</span> }}
      renderTrailing={item => <>{item.state?.state === 'busy' && <span className="ca-action-status">Working</span>}{item.state?.state === 'active' && <span className="ca-action-status">Active</span>}{(item.hint || item.more) && <span className="ca-add-hint">{item.id === 'work' && reading ? 'Loading…' : item.more ? <CaretRight size={15} /> : item.hint}</span>}</>}
      renderBeside={item => item.beside && beside.map(a => {
        const Icon = ICONS[a.icon]
        return <button key={a.id} type="button" className="ca-add-beside" role="menuitem" title={a.name} aria-label={a.name} onClick={() => takePage(page, a.id)}><Icon size={16} aria-hidden="true" /></button>
      })}
      footer={list ? null : <p className="ca-add-footnote">PDF, Word, spreadsheets and text up to 10 MB</p>}
    />}
  </>
}
