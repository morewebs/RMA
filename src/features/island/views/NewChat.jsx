// A new chat without leaving the island: the App, the folder, the words.

import { useEffect, useRef, useState } from 'react'
import { CaretDown, X } from '@phosphor-icons/react'
import { attachments } from '../../../attachments.js'
import { HarnessMark } from '../../../brand-marks.jsx'
import { outgoing, takesPictures } from '../../../composer-attachments.js'
import { loadDefaults } from '../../../defaults.js'
import { takeFiles } from '../../../document-input.js'
import { errorCopy } from '../../../error-copy.js'
import { pickable } from '../../../harness-manager.js'
import { harnessLabel } from '../../../harness-names.js'
import { t } from '../../../i18n/index.js'
import { canPickFolder, pickFolder } from '../../../pick-folder.js'
import { hasTauri } from '../../../platform.js'
import PickerMenu from '../../../PickerMenu.jsx'
import { loadRecentWorkspaces } from '../../../settings.js'
import { useAnchoredPicker } from '../../../use-anchored-picker.js'
import { fileFrom } from '../chat-files.js'
import { shell } from '../island-ipc.js'
import { startChat, submitChat } from '../newchat.js'
import { projectName, recentProjects } from '../projects.js'
import { dropError } from '../upload.js'

const LAST = 'openremote-island-folder'
const CHOOSE = 'choose'

const attachKey = (file) => `island-new:${file.token}`

// A dropped file is read and prepared as the composer would, so it rides the
// first message under the same limits.
function useDroppedFile(file, onError) {
  useEffect(() => {
    // A plain browser has no shell to read it from.
    if (!hasTauri || !file || attachments(attachKey(file)).length) return
    shell.readFile(file.token)
      .then((value) => takeFiles(attachKey(file), [fileFrom(value)], { onError }))
      .catch((code) => onError(dropError(code)))
  }, [file?.token])
}

/** `draft` lives with the island, so folding keeps what was typed. */
export default function NewChat({ api, sessions, draft, onDraft, onStarted, onMenu, onDialog, onTyping }) {
  const [apps, setApps] = useState(null)
  const [projects, setProjects] = useState([])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState(null)
  const menus = useAnchoredPicker('island-new')
  const sending = useRef(false)
  const { file } = draft
  useDroppedFile(file, setError)

  useEffect(() => {
    let gone = false
    api?.capabilities().then((res) => { if (!gone) setApps((res?.harnesses ?? []).filter(pickable)) },
      (err) => { if (!gone) setError(errorCopy(err)) })
    api?.projects().then((list) => { if (!gone) setProjects(list) }, () => {})
    return () => { gone = true }
  }, [api])

  const menuOpen = menus.isOpen('app') || menus.isOpen('folder')
  useEffect(() => { onMenu(menuOpen) }, [menuOpen, onMenu])
  useEffect(() => () => onMenu(false), [onMenu])

  const defaults = loadDefaults()
  const row = apps?.find((h) => h.id === draft.harness) ?? apps?.find((h) => h.id === defaults.harness) ?? apps?.[0]
  const folders = recentProjects({
    last: localStorage.getItem(LAST), sessions, recents: loadRecentWorkspaces(), projects,
  })
  const folder = draft.folder ?? folders[0] ?? null

  const choose = async () => {
    onDialog(true)
    try {
      const picked = await pickFolder(t('Choose a folder'))
      if (picked) onDraft({ folder: picked })
      return picked ?? null
    } catch (err) {
      setError(errorCopy(err))
      return null
    } finally {
      onDialog(false)
    }
  }

  const start = async (workspace) => {
    let message = { text: draft.text, attachments: [] }
    if (file) {
      const images = takesPictures(row, row.id)
      const made = outgoing(draft.text, attachments(attachKey(file)), { images, app: harnessLabel(row) })
      if (made.error) return setError(made.error)
      message = { text: made.text, attachments: made.attachments }
    }
    try {
      const id = await startChat(api, {
        harness: row.id, workspace, row, defaults, chatId: draft.chatId, ...message,
      })
      localStorage.setItem(LAST, workspace)
      onStarted(row.id, id)
    } catch (err) {
      if (err.chatId) onDraft({ chatId: err.chatId })
      setError(errorCopy(err))
    }
  }

  const submit = async (event) => {
    event?.preventDefault()
    if (sending.current || !row || !api) return
    sending.current = true
    setBusy(true)
    setError(null)
    try {
      await submitChat({ text: draft.text, folder, pick: choose, start })
    } finally {
      sending.current = false
      setBusy(false)
    }
  }

  const folderItems = [
    ...folders.map((path) => ({ id: path, name: projectName(path), detail: path })),
    ...(canPickFolder ? [{ id: CHOOSE, name: t('Choose a folder') }] : []),
  ]

  return (
    <form className="isl-new" onSubmit={submit}>
      <div className="isl-new-row">
        <button type="button" className="isl-text-button" disabled={!row || Boolean(draft.chatId)}
          aria-label={t('App')} {...menus.trigger('app')}>
          {row && <HarnessMark harness={row.id} size={12} />}
          <span>{row ? harnessLabel(row) : apps ? t('No App is ready') : t('Loading')}</span>
          <CaretDown aria-hidden="true" />
        </button>
        <button type="button" className="isl-text-button isl-folder" disabled={Boolean(draft.chatId)}
          aria-label={t('Folder')} title={folder ?? undefined} {...menus.trigger('folder')}>
          <span className="pv">{folder ? projectName(folder) : t('Choose a folder')}</span>
          <CaretDown aria-hidden="true" />
        </button>
        {file && (
          <span className="isl-file">
            <span className="pv">{file.name}</span>
            <button type="button" className="isl-button" aria-label={t('Leave the file out')} title={t('Leave the file out')}
              onClick={() => onDraft({ file: null })}>
              <X aria-hidden="true" />
            </button>
          </span>
        )}
      </div>
      <div className="isl-new-row">
        <input className="isl-field isl-autofocus pv" value={draft.text} aria-label={t('What should the chat do?')}
          placeholder={file ? t('What do you want to know about {name}?', { name: file.name }) : t('What should the chat do?')}
          onChange={(event) => {
            onDraft({ text: event.target.value })
            onTyping()
          }} />
        <button type="submit" className="isl-text-button isl-primary" disabled={busy || !row || !draft.text.trim()}>
          {busy ? t('Starting') : t('Start')}
        </button>
      </div>
      <div className={`isl-hint${error ? ' is-error' : ''}`} role={error ? 'alert' : undefined}>
        {error ?? t('Starts the chat on this Machine with your new chat settings.')}
      </div>
      {menus.isOpen('app') && (
        <PickerMenu portal compact hideSearch label={t('App')} groups={null} selectedId={row?.id}
          items={(apps ?? []).map((h) => ({ id: h.id, name: harnessLabel(h) }))}
          onChoose={(harness) => { onDraft({ harness }); menus.close() }} {...menus.menu} />
      )}
      {menus.isOpen('folder') && (
        <PickerMenu portal compact hideSearch wide label={t('Folder')} groups={null} selectedId={folder}
          className="isl-folder-menu" items={folderItems} renderSubline={(item) => item.detail}
          onChoose={(id) => {
            menus.close()
            if (id === CHOOSE) choose()
            else onDraft({ folder: id })
          }} {...menus.menu} />
      )}
    </form>
  )
}
