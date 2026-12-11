import React, { useEffect } from 'react'
import { createRoot } from 'react-dom/client'
import { WebConsoleProvider, useWebConsole } from '../../src/web/console.jsx'
import { POLL_MS } from '../../src/web/poll.js'
import { saveTokens } from '../../src/web/session.js'

const machine = { id: 'fixture-machine', name: 'Fixture machine', kind: 'machine', online: true }
const session = { id: 'fixture-chat', executor: machine.id, harness: 'claude', title: 'Fixture chat', status: 'idle' }
const message = (seq, text) => ({ seq, type: 'message.added', message: { id: String(seq), role: 'assistant', text } })
const tokens = { access: 'fixture-access' }
saveTokens(tokens)
const fetch = window.fetch
window.fetch = (url, init) => url === '/fixture-account/devices'
  ? Promise.resolve(Response.json({ devices: [machine] }))
  : fetch(url, init)

const requests = []
let summaryReads = 0
const timeouts = window.setTimeout
// Hold scheduled chat polls so the test can distinguish an action-triggered
// read from the next scheduled beat, without measuring a wall-clock deadline.
window.setTimeout = (fn, delay, ...args) => delay === POLL_MS ? 0 : timeouts(fn, delay, ...args)
const peer = {
  ensureDevice: async () => ({ id: 'fixture-browser' }),
  fetchFor: () => async (url) => {
    const { pathname, searchParams } = new URL(url)
    if (pathname === '/sync/summary') {
      summaryReads++
      return Response.json({ sessions: [{ ...session, head: 3 }] })
    }
    if (pathname.startsWith('/sync/sessions/')) {
      const from = Number(searchParams.get('from'))
      return new Promise((resolve) => requests.push({ from, reply: (events, head = 3) => resolve(Response.json({ events, head })) }))
    }
    if (pathname === '/capabilities') return Response.json({ harnesses: [] })
    if (pathname.endsWith('/prompts')) return Response.json({ ok: true })
    return Response.json([])
  },
}

function Probe() {
  const state = useWebConsole()
  useEffect(() => { window.consoleState = state }, [state])
  return <output>{state.chatLoads[session.id] === 'ready'
    ? state.chats[session.id]?.timeline.map((item) => item.text).join(' | ')
    : 'Loading chat'}</output>
}

window.fixture = {
  reads: () => requests.map(({ from }) => from),
  summaryReads: () => summaryReads,
  catchUp: () => document.dispatchEvent(new Event('visibilitychange')),
  open: () => {
    window.consoleState.ensureChat(window.consoleState.sessions[0])
    window.consoleState.watchChats([session.id])
  },
  firstPage: () => requests.find(({ from }) => from === 0).reply([
    { seq: 0, type: 'session.created', session }, message(1, 'First page'),
  ]),
  nextPage: () => requests.find(({ from }) => from === 2).reply([message(2, 'Next page')]),
  send: () => window.consoleState.sendPrompt(session.id, 'Fixture prompt'),
  freshPage: () => requests.find(({ from }) => from === 3).reply([message(3, 'After send')], 4),
}

createRoot(document.getElementById('root')).render(
  <WebConsoleProvider peer={peer} tokens={tokens} target={{ api: '/fixture-account', issuer: 'fixture' }} initialMachineId={machine.id}>
    <Probe />
  </WebConsoleProvider>,
)
