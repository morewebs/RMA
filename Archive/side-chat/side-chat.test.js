import assert from 'node:assert/strict'
import test from 'node:test'
import {
  SIDE_CHAT_STORAGE_KEY,
  appendSideMessage,
  buildSideChatBrief,
  clearSideChat,
  emptySideChats,
  formatTakeawayForMain,
  getSideChat,
  latestTakeawayCandidate,
  loadSideChats,
  mergeTakeawayIntoDraft,
  normalizeSideAnchor,
  parseBtwCommand,
  saveSideChats,
  setSideAnchor,
} from './side-chat.js'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => map.set(key, String(value)),
    removeItem: (key) => map.delete(key),
  }
}

test('parseBtwCommand recognizes /btw with or without a question and ignores other inputs', () => {
  assert.deepEqual(parseBtwCommand('/btw'), { command: 'btw', question: '', hasQuestion: false })
  assert.deepEqual(parseBtwCommand('  /BTW   why does retry double?  '), {
    command: 'btw',
    question: 'why does retry double?',
    hasQuestion: true,
  })
  assert.equal(parseBtwCommand('/help'), null)
  assert.equal(parseBtwCommand('/usr/bin/btw'), null)
  assert.equal(parseBtwCommand('regular message'), null)
})

test('normalizeSideAnchor and buildSideChatBrief frame read-only context safely with dynamic fences', () => {
  assert.equal(normalizeSideAnchor({}), null)
  const anchor = normalizeSideAnchor({
    message_id: 'msg-14',
    file_path: 'src/retry.js',
    line_range: 'L12-L18',
    excerpt: '```js\nbackoff *= 2\n```',
  })
  assert.equal(anchor.file_path, 'src/retry.js')
  assert.equal(anchor.message_id, 'msg-14')

  const brief = buildSideChatBrief({
    mainChat: { id: 'chat-1', title: 'Fix retries', harness: 'codex', workspace: '/work/app' },
    anchor,
    question: 'Is there an upper cap?',
  })
  assert.match(brief, /Read-only side question \(\/btw\)/)
  assert.match(brief, /App Codex/)
  assert.match(brief, /src\/retry\.js:L12-L18/)
  assert.match(brief, /````\n```js/)
  assert.match(brief, /Question: Is there an upper cap\?/)
  assert.equal(brief.includes('\u2014'), false)
})

test('formatTakeawayForMain and mergeTakeawayIntoDraft preserve unsaved composer text cleanly', () => {
  assert.equal(formatTakeawayForMain({ conclusion: '   ' }), '')
  const formatted = formatTakeawayForMain({
    conclusion: 'Yes, RETRY_CAP_MS caps backoff at 5000ms.',
    question: 'Is there an upper cap?',
    anchor: { file_path: 'src/retry.js', line_range: 'L12-L18' },
  })
  assert.match(formatted, /^Side-chat takeaway \(`src\/retry\.js:L12-L18` - re: "Is there an upper cap\?"\):/)
  assert.match(formatted, /RETRY_CAP_MS caps backoff at 5000ms/)
  assert.equal(formatted.includes('\u2014'), false)

  assert.equal(mergeTakeawayIntoDraft('', formatted), formatted)
  assert.equal(mergeTakeawayIntoDraft('Draft note', formatted), `Draft note\n\n${formatted}`)
  assert.equal(mergeTakeawayIntoDraft(formatted, formatted), formatted)
})

test('local side-chat session map tracks messages, anchor, latest candidate, and storage fallback', () => {
  const storage = memoryStorage()
  storage.setItem(SIDE_CHAT_STORAGE_KEY, '{corrupt')
  assert.deepEqual(loadSideChats(storage), emptySideChats())

  let map = emptySideChats()
  map = setSideAnchor(map, 'chat-1', { message_id: 'm1', excerpt: 'diff line' }, { now: 10 })
  map = appendSideMessage(map, 'chat-1', { role: 'user', text: 'Why is this guarded?', id: 'u1', now: 20 })
  map = appendSideMessage(map, 'chat-1', { role: 'assistant', text: 'To prevent concurrent writes.', id: 'a1', now: 30 })

  const session = getSideChat(map, 'chat-1')
  assert.equal(session.messages.length, 2)
  assert.deepEqual(latestTakeawayCandidate(session), {
    conclusion: 'To prevent concurrent writes.',
    question: 'Why is this guarded?',
  })

  assert.equal(saveSideChats(map, storage), true)
  const reloaded = loadSideChats(storage)
  assert.equal(reloaded['chat-1'].messages.length, 2)
  assert.equal(reloaded['chat-1'].anchor.message_id, 'm1')

  const cleared = clearSideChat(reloaded, 'chat-1')
  assert.equal(getSideChat(cleared, 'chat-1'), null)
  assert.equal(saveSideChats(cleared, storage), true)
  assert.equal(storage.getItem(SIDE_CHAT_STORAGE_KEY), null)
})
