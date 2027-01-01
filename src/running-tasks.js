// The commands a chat's App has running (`GET /sessions/{id}/tasks`), as the
// strip above the message box shows them. The App decides what is in the
// list; agents and workers never are. Pure: tested without a DOM.

import { commandSummary, shellInner } from './command-card.js'

export const SEEN_KEY = 'openremote-seen-failed-tasks'
const SEEN_KEPT = 200

// Recognize literal setup steps at the start of a shell command. More complex
// steps stay in the label; the inspector always keeps the complete command.
const SETUP_WORD = /(?:'[^']*'|"(?:[^"\\`$]|\\[-\w.])*"|[-\w.:/~]+(?:\\[-\w.:/~]+)*)/.source
const SETUP_PREFIX = new RegExp(`^(?:(?:cd ${SETUP_WORD}|\\$env:[\\w]+ *= *${SETUP_WORD}) *(?:;|&&) *)+`, 'i')

export function taskCommandLabel(command) {
  return command.replace(SETUP_PREFIX, '') || command
}

// A script's file and listening port usually distinguish two copies of the
// same runner. Leave compound commands and unfamiliar invocations alone.
export function taskLabel(task) {
  const launch = taskCommandLabel(task.title)
  const script = /^(?:node|python3?|ruby|bun|bash|sh|pwsh -File) (?:[\w./:\\-]*[/\\])?([\w.-]+\.(?:[cm]?js|ts|py|rb|sh|ps1))(?= |$)/i
  const name = task.titleIsCommand ? launch.replace(script, '$1') : task.title
  const setup = task.command.match(SETUP_PREFIX)?.[0] ?? ''
  const port = /\$env:(?:\w+_)?PORT *= *['"]?(\d{1,5})['"]? *(?:;|&&)/i.exec(setup)?.[1]
  return { name, port: Number(port) > 0 && Number(port) <= 65535 ? port : null }
}

// The answer as rows, or null for one that is no list.
export function readTasks(answer) {
  if (!Array.isArray(answer?.tasks)) return null
  return answer.tasks
    .filter((task) => typeof task?.id === 'string' && (task.state === 'running' || task.state === 'failed'))
    .map((task) => {
      const command = typeof task.command === 'string' ? shellInner(task.command).trim() : ''
      const summary = commandSummary(task.command, Infinity)
      const title = typeof task.title === 'string' ? task.title.trim() : ''
      return {
        id: task.id,
        title: title || summary || 'Background command',
        titleIsCommand: !title && Boolean(summary),
        command,
        failed: task.state === 'failed',
        forMs: Number.isFinite(task.for_ms) ? Math.max(0, task.for_ms) : 0,
        output: typeof task.output === 'string' ? task.output : '',
        canStop: task.can_stop === true && task.state === 'running',
      }
    })
}

export const seenId = (chatId, taskId) => `${chatId}/${taskId}`

// What the strip shows: all that runs, and each failure until it was seen.
// Keep the inspected failure on screen until the reader goes back.
export function shownTasks(tasks, { chatId, seen = [], held = null }) {
  return tasks.filter((task) => !task.failed || task.id === held || !seen.includes(seenId(chatId, task.id)))
}

// The strip's words, or null when there is nothing to say.
export function stripWords(tasks) {
  const failed = tasks.filter((task) => task.failed).length
  const running = tasks.length - failed
  const count = (n) => `${n} ${n === 1 ? 'task' : 'tasks'}`
  if (!tasks.length) return null
  if (!running) return `${count(failed)} failed`
  return failed ? `${count(running)}, ${failed} failed` : count(running)
}

// How long until the App is asked again, or null for not at all. Only a turn
// starts a task, so a chat at rest with none running is left alone.
export function askAgainIn({ working, tasks, open }) {
  if (open) return 2_000
  return working || tasks.some((task) => !task.failed) ? 3_000 : null
}

// A running task's time goes on between two answers.
export function ranFor(task, readAt, now) {
  return task.failed ? task.forMs : task.forMs + Math.max(0, now - readAt)
}

export function readSeen(storage = globalThis.localStorage) {
  try {
    const seen = JSON.parse(storage.getItem(SEEN_KEY) ?? '[]')
    return Array.isArray(seen) ? seen.filter((id) => typeof id === 'string') : []
  } catch {
    return []
  }
}

// The failures in `tasks` are seen now. The same list when nothing is new.
export function noteSeen(seen, chatId, tasks, storage = globalThis.localStorage) {
  const added = tasks.filter((task) => task.failed).map((task) => seenId(chatId, task.id)).filter((id) => !seen.includes(id))
  if (!added.length) return seen
  const next = [...seen, ...added].slice(-SEEN_KEPT)
  try {
    storage.setItem(SEEN_KEY, JSON.stringify(next))
  } catch {
    /* no storage: seen until the window closes */
  }
  return next
}
