import assert from 'node:assert/strict'
import test from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { useTeams } from './use-team.js'

// Signed out, or signed in before the account has arrived: the shell that
// holds the team directory still draws, with no team chosen.
test('the team directory draws with no account, whether it is signed out or not loaded yet', () => {
  for (const accountId of [null, undefined]) {
    let directory = null
    const Probe = () => {
      directory = useTeams(null, accountId)
      return null
    }
    assert.doesNotThrow(() => renderToStaticMarkup(createElement(Probe)), String(accountId))
    assert.equal(directory.selected, null)
    assert.deepEqual(directory.teams, [])
    assert.deepEqual(directory.news, [])
  }
})
