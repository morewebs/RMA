// A chat or a request as one sentence, for a screen reader.

import { t } from '../../i18n/index.js'
import { harnessName } from '../../harness-names.js'
import { canonical } from '../../status-words.js'
import { approvalTarget } from '../../decision-text.js'

const lowerFirst = (text) => (text ? text[0].toLowerCase() + text.slice(1) : '')
const join = (parts) => parts.filter(Boolean).join(', ')

function stateWords(row) {
  if (row.attention) {
    if (row.attention.kind === 'question') return t('Waiting for your answer')
    if (row.attention.kind === 'approval') return t('Waiting for your approval')
    return t('Waiting for you')
  }
  const word = canonical(row.status)
  if (word === 'waiting') return t('Waiting for you')
  if (word === 'working' || word === 'starting') return t('Working')
  if (word === 'failed') return t('Stopped on an error')
  if (word === 'stopped') return t('Stopped')
  return t('Idle')
}

/**
 * The chat's name, its App, its state, then the current line when it says
 * more than the state does, then what else the row shows. An empty part is
 * left out.
 */
export function spokenChat(row, line = '', extras = []) {
  const state = stateWords(row)
  const head = join([row.title, row.harness ? harnessName(row.harness) : '', lowerFirst(state)])
  const more = String(line ?? '').trim()
  const said = more && more.toLowerCase() !== state.toLowerCase() ? `${head}. ${more}` : head
  const rest = join(extras)
  return rest ? `${said}. ${rest}` : said
}

/** `decision` may be null when the transcript is not loaded. */
export function spokenRequest({ kind, title, harness, decision = null }) {
  const app = harness ? harnessName(harness) : t('A chat')
  const who = title ? t('{app} in {chat}', { app, chat: title }) : app
  if (kind === 'question') return t('Question: {who} asks you something', { who })
  const command = decision?.harness_request?.input?.command
  const wants = typeof command === 'string' && command
    ? t('wants to run {command}', { command })
    : decision?.tool_name ? t('wants to use {tool}', { tool: approvalTarget(decision) }) : t('wants your OK')
  return t('Approval needed: {who} {wants}', { who, wants })
}
