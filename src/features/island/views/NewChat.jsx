// A new chat without leaving the island: the App, the folder, the words.

import { useEffect, useRef, useState } from 'react'
import { CaretDown, X } from '@phosphor-icons/react'
import { attachments, removeAttachment } from '../../../attachments.js'
import { HarnessMark } from '../../../brand-marks.jsx'
import { takesPictures } from '../../../composer-attachments.js'
import { takeFiles } from '../../../document-input.js'
import { machinePickerItems, machinesKnown } from '../../../cloud.js'
import { errorCopy } from '../../../error-copy.js'
import { pickable } from '../../../harness-manager.js'
import { appTag, harnessLabel } from '../../../harness-names.js'
import { t } from '../../../i18n/index.js'
import { loadPermission } from '../../../last-permission.js'
import { loadStart, rememberLast, resolveStart } from '../../../new-chat-start.js'
import { canonicalPermissionId, permissionModeItems, permissionModeLabel } from '../../../permission-modes.js'
import { canPickFolder, pickFolder } from '../../../pick-folder.js'
import { hasTauri } from '../../../platform.js'
import PickerMenu from '../../../PickerMenu.jsx'
import { loadPresets } from '../../../presets.js'
import { usePrivacyMode } from '../../../privacy.js'
import { loadRecentWorkspaces } from '../../../settings.js'
import { useAnchoredPicker } from '../../../use-anchored-picker.js'
import { fileFrom } from '../chat-files.js'
import { shell } from '../island-ipc.js'
import { firstMessage, startChat, startPermission, submitChat } from '../newchat.js'
import { folderItems, placeKey, placeOf, projectName, recentPlaces } from '../projects.js'
import { dropError } from '../upload.js'

const LAST = 'openremote-island-folder'
const CHOOSE = 'choose'
// The other Machines as they were last seen, so the card opens with them. Null
// until they are known.
let seenMachines = null
// How soon to ask again, before and after they are known.
const ASK_MS = 1500
const LOOK_MS = 10_000
// The two that have a terminal of their own to run in; Windows alone for now.
const TERMINAL_APPS = ['claude', 'codex']
const HAS_TERMINAL = hasTauri && typeof navigator !== 'undefined' && /Win/i.test(navigator.platform)

const attachKey = (file) => `island-new:${file.token}`

// Once for each file, however often the card is drawn again: answers why it
// could not be taken, or null.
const reads = new Map()
function readDropped(file) {
  if (!reads.has(file.token)) {
    let problem = null
    reads.set(file.token, shell.readFile(file.token).then(
      (value) => takeFiles(attachKey(file), [fileFrom(value)], { onError: (words) => { problem = words } })
        .then(() => problem),
      (code) => dropError(code),
    ))
  }
  return reads.get(file.token)
}

// A dropped file is read and prepared as the composer would, so it rides the
// first message under the same limits.
function useDroppedFile(file, onDraft) {
  useEffect(() => {
    // A plain browser has no shell to read it from.
    if (!hasTauri || !file) return undefined
    let gone = false
    readDropped(file).then((problem) => {
      if (!gone && problem) onDraft({ error: problem, fileProblem: problem })
    })
    return () => { gone = true }
  }, [file?.token])
}

/**
 * `draft` lives with the island, so folding keeps what was typed, what went
 * wrong and whether it is on its way.
 */
export default function NewChat({ api, sessions, draft, onDraft, onSettle, onStarted, onMenu, onDialog, onKeyboard, onTyping }) {
  // The Apps of each Machine asked, by its id: '' is this one.
  const [appsOf, setAppsOf] = useState({})
  const [projects, setProjects] = useState([])
  const [machines, setMachines] = useState(seenMachines)
  const menus = useAnchoredPicker('island-new')
  const sending = useRef(false)
  const field = useRef(null)
  const privacy = usePrivacyMode()
  const { file, error = null } = draft
  const busy = Boolean(draft.sending)
  const setError = (words) => onDraft({ error: words })
  useDroppedFile(file, onDraft)

  useEffect(() => {
    if (!api) return undefined
    let gone = false
    let timer
    api.projects().then((list) => { if (!gone) setProjects(list) }, () => {})
    // The other Machines a chat can start on. Signed out, there are none.
    const ask = async () => {
      let known = false
      try {
        const [cloud, answer] = await Promise.all([api.cloud(), api.cloudDevices()])
        known = machinesKnown(cloud, answer?.devices)
        if (known) seenMachines = machinePickerItems(answer?.devices, cloud?.device?.id).filter(({ id }) => id)
      } catch { /* Asked again. */ }
      if (gone) return
      if (known) setMachines(seenMachines)
      timer = setTimeout(ask, known ? LOOK_MS : ASK_MS)
    }
    void ask()
    return () => {
      gone = true
      clearTimeout(timer)
    }
  }, [api])

  const menuOpen = menus.isOpen('app') || menus.isOpen('folder')
  useEffect(() => { onMenu(menuOpen) }, [menuOpen, onMenu])
  useEffect(() => () => onMenu(false), [onMenu])

  const newChats = { start: loadStart(), setups: loadPresets(), permissions: loadPermission() }
  const folders = recentPlaces({
    last: placeOf(localStorage.getItem(LAST)), sessions, recents: loadRecentWorkspaces(), projects, machines,
  })
  const folder = draft.folder ?? folders[0] ?? null
  const machine = folder?.machine ?? null
  const there = machine ? machines?.find(({ id }) => id === machine) ?? null : null
  const machineName = there?.name ?? null
  // Whether the folder's Machine can start a chat now.
  const canStart = !machine || Boolean(there?.online)
  const apps = appsOf[machine ?? ''] ?? null
  useEffect(() => {
    if (!canStart) return undefined
    let gone = false
    api?.device(machine).capabilities().then((res) => {
      if (!gone) setAppsOf((all) => ({ ...all, [machine ?? '']: (res?.harnesses ?? []).filter(pickable) }))
    }, (err) => { if (!gone) setError(errorCopy(err)) })
    return () => { gone = true }
  }, [api, machine, canStart])

  const row = apps?.find((h) => h.id === draft.harness)
    ?? apps?.find((h) => h.id === resolveStart({ ...newChats, apps }).harness) ?? apps?.[0]
  // The island has no permission control, so it says what the chat may do.
  const mode = row && permissionModeItems(row.permission_modes).length
    ? startPermission(row, newChats) ?? row.default_permission ?? null : null

  const choose = async () => {
    onDialog(true)
    try {
      const picked = await pickFolder(t('Choose a folder'))
      const place = placeOf(picked)
      if (place) onDraft({ folder: place })
      return place
    } catch (err) {
      setError(errorCopy(err))
      return null
    } finally {
      onDialog(false)
      // The dialog had the keyboard.
      onKeyboard(field.current)
    }
  }

  // It can land after the card has gone, so the island keeps the answer.
  const start = async (place) => {
    const held = file ? attachments(attachKey(file)) : []
    const message = firstMessage(draft.text, file, held, {
      problem: draft.fileProblem, images: takesPictures(row, row.id), app: harnessLabel(row),
    })
    if (message.error) return setError(message.error)
    onDraft({ sending: true })
    try {
      const id = await startChat(api, {
        harness: row.id, workspace: place.path, machine: place.machine, row, newChats, chatId: draft.chatId, onCreated: rememberLast, ...message,
      })
      localStorage.setItem(LAST, placeKey(place))
      for (const { id: taken } of held) removeAttachment(attachKey(file), taken)
      onStarted(row.id, id)
    } catch (err) {
      // A chat that has since gone is not one to try again.
      const chatId = err.status === 404 ? null : err.chatId ?? draft.chatId
      onSettle({ chatId, error: errorCopy(err) })
    }
  }

  const submit = async (event) => {
    event?.preventDefault()
    if (sending.current || busy || !row || !api || !canStart) return
    sending.current = true
    setError(null)
    try {
      await submitChat({ text: draft.text, folder, pick: choose, start })
    } finally {
      sending.current = false
    }
  }

  // The words go to the App in the person's own terminal; RMA only watches.
  const runInTerminal = async () => {
    if (sending.current || busy) return
    sending.current = true
    setError(null)
    try {
      const place = folder ?? await choose()
      if (!place) return
      onDraft({ sending: true })
      await shell.runInTerminal(row.id, place.path, draft.text)
      localStorage.setItem(LAST, placeKey(place))
      onStarted(row.id)
    } catch {
      onSettle({ error: t("Couldn't open a terminal in this folder.") })
    } finally {
      sending.current = false
    }
  }
  const terminal = HAS_TERMINAL && TERMINAL_APPS.includes(row?.id) && !file && !draft.chatId && !machine

  const rows = [
    ...folderItems(folders, machines ?? []),
    ...(canPickFolder ? [{ id: CHOOSE, name: t('Choose a folder') }] : []),
  ]

  return (
    <form className="isl-new" onSubmit={submit}>
      <div className="isl-new-row">
        <button type="button" className="isl-text-button" disabled={!row || Boolean(draft.chatId)}
          aria-label={t('App')} {...menus.trigger('app')}>
          {row && <HarnessMark harness={row.id} size={12} />}
          <span>{row ? harnessLabel(row) : apps ? t('No App is ready') : there && !canStart ? t('App') : t('Loading')}</span>
          <CaretDown aria-hidden="true" />
        </button>
        <button type="button" className="isl-text-button isl-folder" disabled={Boolean(draft.chatId)}
          aria-label={t('Folder')} title={privacy ? undefined : folder?.path} {...menus.trigger('folder')}>
          <span className="pv">{!folder ? t('Choose a folder')
            : machineName ? t('{folder} on {machine}', { folder: projectName(folder.path), machine: machineName }) : projectName(folder.path)}</span>
          <CaretDown aria-hidden="true" />
        </button>
        {file && (
          <span className="isl-file">
            <span className="pv">{file.name}</span>
            <button type="button" className="isl-button" aria-label={t('Leave the file out')} title={t('Leave the file out')}
              onClick={() => onDraft({ file: null, fileProblem: null, error: null })}>
              <X aria-hidden="true" />
            </button>
          </span>
        )}
      </div>
      <div className="isl-new-row">
        <input ref={field} className="isl-field isl-autofocus pv" value={draft.text} aria-label={t('What should the chat do?')}
          onPointerDown={(event) => onKeyboard(event.currentTarget)}
          placeholder={file ? t('What do you want to know about {name}?', { name: file.name }) : t('What should the chat do?')}
          onChange={(event) => {
            onDraft({ text: event.target.value })
            onTyping()
          }} />
        {terminal && (
          <button type="button" className="isl-text-button" disabled={busy} onClick={runInTerminal}
            title={t('Opens your terminal in this folder with the App and your words.')}>
            {t('Run in my terminal')}
          </button>
        )}
        <button type="submit" className="isl-text-button isl-primary" disabled={busy || !row || !canStart || !draft.text.trim()}>
          {busy ? t('Starting') : t('Start')}
        </button>
      </div>
      <div className={`isl-hint${error ? ' is-error' : ''}`} role={error ? 'alert' : undefined}>
        {error ?? (there && !canStart ? t('{machine} is offline. Choose another folder, or wait for it.', { machine: machineName }) : mode
          ? <>{machine ? t('Permission:') : t('Starts the chat on this Machine. Permission:')} <span className={canonicalPermissionId(mode) === 'bypass_permissions' ? 'isl-full' : undefined}>
              {permissionModeLabel(row.permission_modes, mode)}</span></>
          : machine ? t('Starts with your new chat settings.') : t('Starts the chat on this Machine with your new chat settings.'))}
      </div>
      {menus.isOpen('app') && (
        <PickerMenu portal compact hideSearch className="isl-menu" label={t('App')} groups={null} selectedId={row?.id}
          items={(apps ?? []).map((h) => ({ id: h.id, name: harnessLabel(h), tag: appTag(h.id) }))}
          onChoose={(harness) => { onDraft({ harness }); menus.close() }} {...menus.menu} align="left" />
      )}
      {menus.isOpen('folder') && (
        <PickerMenu portal compact hideSearch wide label={t('Folder')} groups={null} selectedId={placeKey(folder)}
          className="isl-folder-menu isl-menu" items={rows}
          renderSubline={(item) => item.path && <span className="isl-folder-path pv">{item.path}</span>}
          onChoose={(id) => {
            menus.close()
            if (id === CHOOSE) choose()
            else onDraft({ folder: placeOf(id) })
          }} {...menus.menu} align="left" />
      )}
    </form>
  )
}
