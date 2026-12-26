// A chat's running tasks for the preview: commands that run, fail and finish
// when they are told to. Say `demo tasks 3` in a chat, or steer one with
// `POST /__preview/tasks {"chat": id, "run": 3}`; `fail` and `finish` end that
// many of the oldest, and `stoppable: false` starts tasks with no Stop.

const SAMPLES = [
  { title: 'Start the dev server', command: 'npm run dev', lines: ['VITE v7.1.4 ready in 612 ms', '  Local: http://localhost:5173/', 'page reload src/App.jsx'], error: 'Error: listen EADDRINUSE: address already in use 127.0.0.1:5173' },
  { title: 'Watch the unit tests', command: 'npm test -- --watch', lines: ['Test files 41 passed (41)', 'Waiting for file changes...'], error: 'FAIL src/sidebar-list.test.js (2 failed)' },
  { title: null, command: 'cargo build --workspace', lines: ['Compiling openremote-core v0.6.14', 'Compiling openremote-daemon v0.6.14'], error: 'error: could not compile `openremote-daemon` (bin) due to 1 previous error' },
]

const KEPT_FAILURES = 10

export function createMockTasks({ now = Date.now } = {}) {
  const chats = new Map()
  let next = 1

  const listOf = (chat) => chats.get(chat) ?? []
  const running = (chat) => listOf(chat).filter((task) => !task.failedAt)
  const keep = (chat, list) => (list.length ? chats.set(chat, list) : chats.delete(chat))

  function run(chat, count, stoppable = true) {
    const added = Array.from({ length: count }, () => {
      const id = `task-${next}`
      const sample = SAMPLES[(next - 1) % SAMPLES.length]
      next += 1
      return { id, sample, stoppable, startedAt: now() }
    })
    keep(chat, [...listOf(chat), ...added])
  }

  function fail(chat, count) {
    for (const task of running(chat).slice(0, count)) task.failedAt = now()
    const over = listOf(chat).filter((task) => task.failedAt).slice(0, -KEPT_FAILURES)
    keep(chat, listOf(chat).filter((task) => !over.includes(task)))
  }

  function finish(chat, count) {
    const done = running(chat).slice(0, count)
    keep(chat, listOf(chat).filter((task) => !done.includes(task)))
  }

  function read(chat, output) {
    return { tasks: listOf(chat).map(({ id, sample, stoppable, startedAt, failedAt }) => {
      const ran = (failedAt ?? now()) - startedAt
      const line = failedAt ? sample.error : sample.lines[Math.min(sample.lines.length - 1, Math.floor(ran / 4000))]
      return {
        id, ...(sample.title && { title: sample.title }), command: sample.command, state: failedAt ? 'failed' : 'running',
        for_ms: ran, ...((output || failedAt) && { output: line }), can_stop: stoppable && !failedAt,
      }
    }) }
  }

  return {
    reset: () => chats.clear(),
    // The App's process ended, and what it ran with it.
    forget: (chat) => chats.delete(chat),
    // A message that asks for tasks. True when it was one.
    said(chat, text) {
      const asked = /^demo tasks (\d+)\b/i.exec(text ?? '')
      if (asked) run(chat, Math.min(20, Number(asked[1])))
      return Boolean(asked)
    },
    // `{status, body}` for a request that is about tasks, or null.
    handle(method, path, url, body) {
      if (path === '/__preview/tasks' && method === 'POST') {
        if (typeof body.chat !== 'string') return { status: 400, body: { error: 'Name the chat.' } }
        if (body.clear) chats.delete(body.chat)
        if (body.run) run(body.chat, body.run, body.stoppable !== false)
        if (body.fail) fail(body.chat, body.fail)
        if (body.finish) finish(body.chat, body.finish)
        return { status: 200, body: read(body.chat, true) }
      }
      const [, chat, task] = /^\/sessions\/([^/]+)\/tasks(?:\/([^/]+)\/stop)?$/.exec(path) ?? []
      if (!chat) return null
      if (!task && method === 'GET') return { status: 200, body: read(chat, url.searchParams.get('output') === 'true') }
      if (!task || method !== 'POST') return null
      const one = running(chat).find((entry) => entry.id === decodeURIComponent(task))
      if (one && !one.stoppable) return { status: 409, body: { error: 'This chat\'s App does not let RMA stop one task.' } }
      if (one) keep(chat, listOf(chat).filter((entry) => entry !== one))
      return { status: 200, body: read(chat, false) }
    },
  }
}
