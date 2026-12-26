import assert from 'node:assert/strict'
import test from 'node:test'
import { reviewRows, readReviewedRuns, waitingRows, writeReviewedRuns } from './automation-review.js'

test('review lists terminal runs newest first, including failures and unknown outcomes', () => {
  const rules = [
    { id: 'rule-1', name: 'Digest', runs: [
      { id: 'running', status: 'running', started_at: 9 },
      { id: 'old', status: 'completed', started_at: 3, finished_at: 4 },
    ] },
    { id: 'rule-2', name: 'Check', runs: [
      { id: 'failed', status: 'failed', started_at: 5, finished_at: 8 },
      { id: 'unknown', status: 'unknown', started_at: 6, finished_at: 7 },
    ] },
  ]
  const reviewed = new Set(['failed'])
  assert.deepEqual(reviewRows(rules, reviewed).map(({ run }) => run.id), ['unknown', 'old'])
  assert.deepEqual(reviewRows([{ id: 'legacy' }, ...rules], reviewed, true)
    .map(({ ruleName, run }) => [ruleName, run.id]), [
    ['Check', 'failed'], ['Check', 'unknown'], ['Digest', 'old'],
  ])
})

test('review marks can be saved without touching a rule or chat', () => {
  let data = ''
  const storage = { getItem: () => data, setItem: (_, value) => { data = value } }
  assert.deepEqual(readReviewedRuns(storage), new Set())
  assert.equal(writeReviewedRuns(new Set(['run-1', 'run-2']), storage), true)
  assert.deepEqual(readReviewedRuns(storage), new Set(['run-1', 'run-2']))
})

test('a run that waits for a person is listed apart from the ones to mark', () => {
  const rules = [{ id: 'rule-1', name: 'Digest', runs: [
    { id: 'asks', chat: 's1', status: 'running', started_at: 9 },
    { id: 'works', chat: 's2', status: 'running', started_at: 8 },
    { id: 'done', chat: 's3', status: 'completed', started_at: 3, finished_at: 4 },
  ] }]
  const sessions = [{ id: 's1', status: 'waiting' }, { id: 's2', status: 'working' }, { id: 's3', status: 'waiting' }]
  assert.deepEqual(waitingRows(rules, { sessions }).map(({ run }) => run.id), ['asks'])
  assert.deepEqual(reviewRows(rules, new Set()).map(({ run }) => run.id), ['done'])
})
