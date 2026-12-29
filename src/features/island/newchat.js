// Starting a chat from the island: what new chats start with, then the words.
// Pure but for the daemon calls it is handed.

import { outgoing } from '../../composer-attachments.js'
import { t } from '../../i18n/index.js'
import { carryPermission } from '../../last-permission.js'
import { resolveStart } from '../../new-chat-start.js'

const modelId = (row) => row.model ?? row.id

/** The permission a chat on this App starts with: `newChats` is `{ start, setups, permissions }`. */
export function startPermission(row, newChats) {
  const starts = resolveStart({ ...newChats, apps: [row] })
  return starts.harness === row.id ? starts.permission : carryPermission(newChats.permissions, row)
}

// Another App than theirs starts on its own model, with the permission chosen last.
async function choices(api, harness, row, newChats) {
  const apps = [row]
  let starts = resolveStart({ ...newChats, apps })
  const other = { permissionMode: carryPermission(newChats.permissions, row) ?? undefined }
  if (starts.harness !== harness) return other
  let rows = []
  if (starts.model || starts.effort) {
    const answer = await api.models(harness).catch(() => [])
    rows = (Array.isArray(answer) ? answer : answer?.models ?? []).map((m) => ({ ...m, model: modelId(m) }))
    starts = resolveStart({ ...newChats, apps, models: { app: harness, rows } })
    if (starts.harness !== harness) return other
  }
  // An effort is sent only where the model in hand offers it.
  const offers = rows.find((m) => (starts.model ? m.model === starts.model : m.is_default))
  return {
    model: starts.model ?? undefined,
    effort: offers?.reasoning_efforts?.includes(starts.effort) ? starts.effort : undefined,
    permissionMode: starts.permission ?? undefined,
    endpointId: starts.source ?? undefined,
  }
}

/**
 * Answers the chat's id. A refusal after the chat exists carries it, for the
 * retry. `machine` is the other Machine the folder is on, or null.
 */
export async function startChat(api, {
  harness, workspace, machine = null, text, attachments = [], row, newChats, chatId = null, onCreated = null,
}) {
  let id = chatId
  if (!id) {
    const setup = await choices(machine ? api.device(machine) : api, harness, row, newChats)
    id = (await api.createSession({ harness, workspace, ...(machine && { deviceId: machine, synced: true }), ...setup })).id
    onCreated?.({
      harness, model: setup.model, source: setup.endpointId, effort: setup.effort,
    })
  }
  try {
    await api.prompt(id, text.trim(), [], attachments, { elsewhere: Boolean(machine) })
  } catch (error) {
    error.chatId = id
    throw error
  }
  return id
}

/**
 * The words and the dropped file as the first message, or why it cannot be sent
 * yet. A question about a file never goes without it. `problem` is why the file
 * could not be read, when it could not.
 */
export function firstMessage(text, file, items, { problem = null, images = true, app } = {}) {
  if (!file) return { text, attachments: [] }
  if (!items.length) return { error: problem ?? t('The file is still being read. Try again in a moment.') }
  const made = outgoing(text, items, { images, app })
  return made.error ? { error: made.error } : { text: made.text, attachments: made.attachments }
}

/** Enter or Start: no words, nothing; no folder, the picker first. */
export async function submitChat({ text, folder, pick, start }) {
  if (!text.trim()) return
  const workspace = folder ?? await pick()
  if (workspace) await start(workspace)
}
