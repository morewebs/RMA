import assert from 'node:assert/strict'
import { test } from 'node:test'
import { DaemonApi } from './api/daemon.js'
import { createRecapClient, recapReadout } from './features/recap/client.js'

const prefs = { enabled: true, hide_projects: false, last_shown_week: '' }
const history = { turns: [], decisions: [], prefs }

function clientThat(respond) {
  return createRecapClient(new DaemonApi('http://loopback.test', 'fixture', '', (url, request) => {
    assert.equal(request.headers.Authorization, 'Bearer fixture')
    return respond(new URL(url), request)
  }))
}

test('history uses a Unix seconds cutoff and returns the daemon’s history', async () => {
  const client = clientThat((url, { method }) => {
    assert.equal(method, 'GET')
    assert.equal(url.pathname, '/recap/history')
    assert.equal(url.searchParams.get('since'), '86')
    return Response.json(history)
  })
  assert.deepEqual(await client.history(86), history)
})

test('an unreadable success is an error rather than an empty week', async () => {
  const client = clientThat(() => Response.json({ turns: null }))
  await assert.rejects(client.history(0), /invalid weekly history/)
})

test('the history switch sends only the requested preference change', async () => {
  const client = clientThat((url, { method, body }) => {
    assert.equal(method, 'PUT')
    assert.equal(url.pathname, '/recap/prefs')
    assert.deepEqual(JSON.parse(body), { enabled: false })
    return Response.json({ ...prefs, enabled: false })
  })
  assert.deepEqual(await client.setEnabled(false), { ...prefs, enabled: false })
})

test('clearing history accepts an empty success response', async () => {
  const client = clientThat((url, { method }) => {
    assert.equal(method, 'DELETE')
    assert.equal(url.pathname, '/recap/history')
    return new Response(null, { status: 204 })
  })
  await client.clear()
})

test('the readout includes positive counters and respects hiding project names', () => {
  const summary = {
    totalMinutes: 61, turnCount: 3, filesChanged: 1, linesAdded: 0, linesRemoved: 4,
    commandsRun: 2, questions: 1, permissionsAllowed: 0, permissionsDenied: 2,
    topApp: 'Codex', topProject: 'Local workspace', busiestDay: 'Monday', longestTurnMinutes: 45,
  }
  const { counts, details } = recapReadout(summary, true)
  assert.deepEqual(counts, [
    ['Active time', '1h 1m'], ['Turns', '3'], ['Files changed', '1'],
    ['Lines changed', '+0 / −4'], ['Commands', '2'],
  ])
  assert.deepEqual(details, [
    ['Top App', 'Codex'], ['Busiest day', 'Monday'], ['Longest turn', '45m'],
    ['Approvals', '0 allowed, 2 denied'], ['Questions', '1'],
  ])
  assert.ok(recapReadout(summary, false).details.some(([label, text]) => label === 'Top project' && text === 'Local workspace'))
})
