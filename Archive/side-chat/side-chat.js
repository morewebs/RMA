// Pure logic for `/btw` side chats: ephemeral read-only side questions anchored
// to a quoted message or diff excerpt from the active chat, plus crisp takeaway
// packaging back into the main composer without losing unsaved text.

import { carryAppDraft } from './app-selection.js'
import { harnessName } from './harness-names.js'
import { leadingCommand } from './slash-actions.js'

export const SIDE_CHAT_STORAGE_KEY = 'openremote-side-chats'
export const MAX_SIDE_EXCERPT_CHARS = 1200
export const MAX_SIDE_MESSAGES = 40

function defaultStorage() {
  try {
    return globalThis.sessionStorage ?? null
  } catch {
    return null
  }
}

function cleanString(value) {
  if (typeof value !== 'string') return null
  const trimmed = value.trim()
  return trimmed.length > 0 ? trimmed : null
}

function boundExcerpt(value) {
  const clean = String(value ?? '').replace(/\r\n/g, '\n').trim()
  if (!clean) return ''
  if (clean.length <= MAX_SIDE_EXCERPT_CHARS) return clean
  return `${clean.slice(0, MAX_SIDE_EXCERPT_CHARS - 3)}...`
}

function fenceFor(text) {
  let longest = 2
  for (const match of String(text ?? '').matchAll(/`+/g)) {
    if (match[0].length > longest) longest = match[0].length
  }
  return '`'.repeat(longest + 1)
}

/**
 * Parse a `/btw` side-chat slash command using the console's shared command
 * matcher (`leadingCommand` in `slash-actions.js`). Returns null for anything
 * other than `/btw`.
 */
export function parseBtwCommand(text) {
  const lead = leadingCommand(text)
  if (!lead || lead.name.toLowerCase() !== 'btw') return null
  const question = lead.args.trim()
  return {
    command: 'btw',
    question,
    hasQuestion: question.length > 0,
  }
}

/**
 * Normalize a quoted message or diff anchor `{ message_id, excerpt, file_path }`.
 * Returns null when no meaningful reference is present.
 */
export function normalizeSideAnchor(raw) {
  if (!raw || typeof raw !== 'object') return null
  const message_id = cleanString(raw.message_id ?? raw.messageId)
  const file_path = cleanString(raw.file_path ?? raw.filePath)
  const line_range = cleanString(raw.line_range ?? raw.lineRange)
  const excerpt = boundExcerpt(raw.excerpt)
  if (!message_id && !file_path && !excerpt) return null
  return {
    message_id,
    file_path,
    line_range,
    excerpt,
  }
}

/**
 * Build a read-only side-chat brief referencing the main chat and optional
 * quoted message/diff excerpt without mutating the main transcript.
 */
export function buildSideChatBrief({ mainChat = null, anchor = null, question = '' } = {}) {
  const cleanAnchor = normalizeSideAnchor(anchor)
  const cleanQuestion = String(question ?? '').trim()
  const lines = [
    'Read-only side question (/btw) anchored to the active chat.',
    'Answer concisely without modifying files, running commands, or mutating the main conversation.',
  ]

  if (mainChat) {
    const meta = []
    if (mainChat.title) meta.push(`chat "${mainChat.title}"`)
    if (mainChat.id) meta.push(`id ${mainChat.id}`)
    if (mainChat.harness) meta.push(`App ${harnessName(mainChat.harness) || mainChat.harness}`)
    if (mainChat.workspace) meta.push(`folder ${mainChat.workspace}`)
    if (meta.length > 0) lines.push(`Context: ${meta.join(' | ')}`)
  }

  if (cleanAnchor) {
    const loc = []
    if (cleanAnchor.file_path) {
      loc.push(
        cleanAnchor.line_range
          ? `${cleanAnchor.file_path}:${cleanAnchor.line_range}`
          : cleanAnchor.file_path,
      )
    }
    if (cleanAnchor.message_id) loc.push(`message ${cleanAnchor.message_id}`)
    lines.push('', `Quoted reference (${loc.join(', ') || 'excerpt'}):`)
    if (cleanAnchor.excerpt) {
      const fence = fenceFor(cleanAnchor.excerpt)
      lines.push(fence, cleanAnchor.excerpt, fence)
    }
  }

  if (cleanQuestion) {
    lines.push('', `Question: ${cleanQuestion}`)
  }

  return lines.join('\n')
}

/**
 * Package a side-chat conclusion cleanly for insertion into the main chat's
 * composer draft. Returns `''` when `conclusion` is empty.
 */
export function formatTakeawayForMain({ conclusion, question = '', anchor = null } = {}) {
  const body = String(conclusion ?? '').trim()
  if (!body) return ''
  const cleanAnchor = normalizeSideAnchor(anchor)
  const cleanQuestion = String(question ?? '').trim().split('\n')[0].trim()

  const refs = []
  if (cleanAnchor?.file_path) {
    refs.push(
      cleanAnchor.line_range
        ? `\`${cleanAnchor.file_path}:${cleanAnchor.line_range}\``
        : `\`${cleanAnchor.file_path}\``,
    )
  } else if (cleanAnchor?.message_id) {
    refs.push(`message \`${cleanAnchor.message_id}\``)
  }
  if (cleanQuestion) {
    const shortQ = cleanQuestion.length > 80 ? `${cleanQuestion.slice(0, 77)}...` : cleanQuestion
    refs.push(`re: "${shortQ}"`)
  }

  const heading = refs.length > 0 ? `Side-chat takeaway (${refs.join(' - ')}):` : 'Side-chat takeaway:'
  return `${heading}\n${body}`
}

/** Merge a formatted takeaway into the main composer draft without dropping unsaved text. */
export function mergeTakeawayIntoDraft(existingDraft, takeaway) {
  return carryAppDraft(String(existingDraft ?? ''), String(takeaway ?? '').trim())
}

// ---- Local side-chat session map (keyed by main chat id) ----

export function emptySideChats() {
  return {}
}

export function createSideChatSession(mainChatId, { anchor = null, now = Date.now() } = {}) {
  return {
    main_chat_id: mainChatId,
    anchor: normalizeSideAnchor(anchor),
    messages: [],
    updated_at: now,
  }
}

export function getSideChat(map, mainChatId) {
  if (!mainChatId || !map || typeof map !== 'object') return null
  return map[mainChatId] ?? null
}

export function setSideAnchor(map, mainChatId, anchor, { now = Date.now() } = {}) {
  if (!mainChatId) return map ?? emptySideChats()
  const base = map ?? emptySideChats()
  const existing = base[mainChatId] ?? createSideChatSession(mainChatId, { now })
  return {
    ...base,
    [mainChatId]: {
      ...existing,
      anchor: normalizeSideAnchor(anchor),
      updated_at: now,
    },
  }
}

export function appendSideMessage(
  map,
  mainChatId,
  { role = 'user', text = '', id = null, now = Date.now() } = {},
) {
  const cleanText = String(text ?? '').trim()
  if (!mainChatId || !cleanText) return map ?? emptySideChats()
  const base = map ?? emptySideChats()
  const existing = base[mainChatId] ?? createSideChatSession(mainChatId, { now })
  const normalizedRole = role === 'assistant' ? 'assistant' : 'user'
  const msg = {
    id: id ?? `sc-${now}-${existing.messages.length + 1}`,
    role: normalizedRole,
    text: cleanText,
    created_at: now,
  }
  const messages = [...existing.messages, msg].slice(-MAX_SIDE_MESSAGES)
  return {
    ...base,
    [mainChatId]: {
      ...existing,
      messages,
      updated_at: now,
    },
  }
}

export function clearSideChat(map, mainChatId) {
  if (!mainChatId || !map || !Object.prototype.hasOwnProperty.call(map, mainChatId)) {
    return map ?? emptySideChats()
  }
  const next = { ...map }
  delete next[mainChatId]
  return next
}

/** Pick the latest assistant answer (or last user note if none answered yet) for 1-click takeaway. */
export function latestTakeawayCandidate(session) {
  const messages = Array.isArray(session?.messages) ? session.messages : []
  if (!messages.length) return null
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    if (messages[i]?.role === 'assistant' && messages[i].text?.trim()) {
      const prevUser = messages.slice(0, i).findLast((m) => m?.role === 'user')
      return { conclusion: messages[i].text.trim(), question: prevUser?.text?.trim() ?? '' }
    }
  }
  const last = messages[messages.length - 1]
  return last?.text?.trim() ? { conclusion: last.text.trim(), question: '' } : null
}

function normalizeSideSession(mainChatId, raw) {
  if (!mainChatId || !raw || typeof raw !== 'object') return null
  const messages = Array.isArray(raw.messages)
    ? raw.messages
        .filter((m) => m && typeof m.id === 'string' && typeof m.text === 'string' && m.text.trim())
        .map((m) => ({
          id: m.id,
          role: m.role === 'assistant' ? 'assistant' : 'user',
          text: m.text.trim(),
          created_at: typeof m.created_at === 'number' && Number.isFinite(m.created_at) ? m.created_at : 0,
        }))
        .slice(-MAX_SIDE_MESSAGES)
    : []
  return {
    main_chat_id: mainChatId,
    anchor: normalizeSideAnchor(raw.anchor),
    messages,
    updated_at: typeof raw.updated_at === 'number' && Number.isFinite(raw.updated_at) ? raw.updated_at : 0,
  }
}

export function loadSideChats(storage = defaultStorage()) {
  if (!storage) return emptySideChats()
  try {
    const parsed = JSON.parse(storage.getItem(SIDE_CHAT_STORAGE_KEY) ?? '{}')
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return emptySideChats()
    const out = {}
    for (const [chatId, raw] of Object.entries(parsed)) {
      const clean = normalizeSideSession(chatId, raw)
      if (clean) out[chatId] = clean
    }
    return out
  } catch {
    return emptySideChats()
  }
}

export function saveSideChats(map, storage = defaultStorage()) {
  if (!storage) return false
  try {
    const clean = {}
    for (const [chatId, raw] of Object.entries(map ?? {})) {
      const session = normalizeSideSession(chatId, raw)
      if (session) clean[chatId] = session
    }
    if (Object.keys(clean).length === 0) storage.removeItem(SIDE_CHAT_STORAGE_KEY)
    else storage.setItem(SIDE_CHAT_STORAGE_KEY, JSON.stringify(clean))
    return true
  } catch {
    return false
  }
}
