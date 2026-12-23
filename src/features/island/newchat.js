// Starting a chat from the island: the new-chat defaults, then the words. Pure
// but for the daemon calls it is handed.

import { outgoing } from '../../composer-attachments.js'
import { t } from '../../i18n/index.js'
import { resolvePermissionWord } from '../../permission-modes.js'

async function choices(api, harness, row, defaults) {
  const model = defaults.harness === harness ? defaults.model ?? undefined : undefined
  let effort = defaults.efforts?.[harness]
  // An effort is sent only where the model in hand offers it.
  if (effort) {
    const models = model ? await api.models(harness).catch(() => []) : []
    const offered = (Array.isArray(models) ? models : models?.models ?? []).find((m) => m.id === model)
    if (!offered?.reasoning_efforts?.includes(effort)) effort = undefined
  }
  const permissionMode = resolvePermissionWord(row?.permission_modes ?? [], defaults.permissions?.[harness] ?? null) ?? undefined
  return { model, effort, permissionMode }
}

/** Answers the chat's id. A refusal after the chat exists carries it, for the retry. */
export async function startChat(api, { harness, workspace, text, attachments = [], row, defaults, chatId = null }) {
  const id = chatId ?? (await api.createSession({ harness, workspace, ...await choices(api, harness, row, defaults) })).id
  try {
    await api.prompt(id, text.trim(), [], attachments)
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
