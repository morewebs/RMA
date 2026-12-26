// Bring in a bot made elsewhere: pick its folder or files, or paste them, see
// what comes along and what is left out, then add it.

import { useRef, useState } from 'react'
import { FolderOpen, UploadSimple, X } from '@phosphor-icons/react'
import { PanelField, PanelFold, useSaving } from './bot-panel-parts.jsx'
import { IMPORT_LAYOUT_LABELS, previewBotImport } from './bots.js'
import { useDialog } from './dialog-focus.js'
import { useBack } from './use-back.js'
import './devices.css'

const MAX_READ = 2 * 1024 * 1024
const count = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`

export default function BotImport({ harnessId, existingIds = [], onImport, onClose }) {
  const panelRef = useRef(null)
  const folderInput = useRef(null)
  const filesInput = useRef(null)
  const [found, setFound] = useState(null)
  const [soul, setSoul] = useState('')
  const [manifest, setManifest] = useState('')
  const saving = useSaving()
  useBack(true, onClose)
  useDialog(panelRef, onClose, { open: true, esc: true })

  const look = (files, extra = {}) => { saving.setError(null); setFound(previewBotImport(files, { harnessId, existingIds, ...extra })) }
  const picked = async (event) => {
    const files = [...(event.target.files ?? [])]
    event.target.value = ''
    if (!files.length) return
    look(await Promise.all(files.map(async (file) => ({
      relativePath: file.webkitRelativePath || file.name,
      content: file.size <= MAX_READ ? await file.text().catch(() => '') : '',
      size: file.size,
    }))))
  }
  const pasted = () => look([
    ...(soul.trim() ? [{ relativePath: 'SOUL.md', content: soul }] : []),
    ...(manifest.trim() ? [{ relativePath: 'bot.json', content: manifest }] : []),
  ], { folderName: 'imported-bot' })
  const add = async () => { if (await saving.run(() => onImport(found.bundle))) onClose() }
  const bot = found?.ok ? found.bundle : null

  return (
    <div className="dv-modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose() }}>
      <div ref={panelRef} className="dv-modal bt-modal" role="dialog" aria-modal="true" aria-label="Import a bot" tabIndex={-1}>
        <div className="dv-modal-head">
          <h2 className="dv-modal-title">Import a bot</h2>
          <button type="button" className="dv-modal-close" onClick={onClose} title="Close"><X size={14} weight="bold" /></button>
        </div>
        <div className="bt-modal-body">
          <div className="bp-form bp-import">
            <p className="bp-hint">From Orca, PandaCode, OpenClaw or a folder of Markdown files. Passwords and keys are left out, it starts on Manual, and anything it does on its own starts paused.</p>
            <div className="bp-actions">
              <input ref={folderInput} type="file" multiple webkitdirectory="" hidden onChange={picked} />
              <input ref={filesInput} type="file" multiple hidden onChange={picked} />
              <button type="button" className={`bt-btn${bot ? '' : ' bt-btn--primary'}`} onClick={() => folderInput.current?.click()}><FolderOpen size={14} aria-hidden="true" />Choose a folder</button>
              <button type="button" className="bt-btn" onClick={() => filesInput.current?.click()}><UploadSimple size={14} aria-hidden="true" />Choose files</button>
            </div>
            <PanelFold label="Paste it instead">
              <PanelField label="Instructions (SOUL.md)"><textarea rows={4} value={soul} onChange={(event) => setSoul(event.target.value)} spellCheck={false} /></PanelField>
              <PanelField label="Settings (bot.json, optional)"><textarea rows={4} value={manifest} placeholder='{"name": "My Bot"}' onChange={(event) => setManifest(event.target.value)} spellCheck={false} /></PanelField>
              <button type="button" className="bt-btn bt-btn--sm" disabled={!soul.trim() && !manifest.trim()} onClick={pasted}>Check it</button>
            </PanelFold>
            {found && !found.ok && <p className="bp-error" role="alert">{found.error}</p>}
            {bot && (
              <section className="bp-found" aria-label="What was found">
                <strong className="pv">{bot.config.name}</strong>
                <p>@{bot.config.handle} · {IMPORT_LAYOUT_LABELS[found.detected_layout] ?? found.detected_layout} · {count(found.automations.length, 'paused routine')} · {found.skipped.length} left out</p>
                {found.warnings.length > 0 && <ul>{found.warnings.map((note, at) => <li key={at}>{note}</li>)}</ul>}
                {found.skipped.length > 0 && (
                  <PanelFold label="What was left out">
                    <ul>{found.skipped.map((item, at) => <li key={`${item.relative_path}-${at}`}><code>{item.relative_path}</code>: {item.detail}</li>)}</ul>
                  </PanelFold>
                )}
              </section>
            )}
            {saving.error && <p className="bp-error" role="alert">{saving.error}</p>}
          </div>
        </div>
        <footer className="bt-modal-foot">
          <button type="button" className="bt-btn bt-btn--quiet" onClick={onClose}>Cancel</button>
          <button type="button" className="bt-btn bt-btn--primary" disabled={!bot || saving.busy} onClick={add}>{saving.busy ? 'Adding…' : bot ? `Add ${bot.config.name}` : 'Add'}</button>
        </footer>
      </div>
    </div>
  )
}
