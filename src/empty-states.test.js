// The first-day empty states, in the console's voice: each says what the
// thing is for, what to do next, and whether it is empty or still loading,
// and none of them renders a button whose first step is somewhere else. The
// copy lives in view components with no renderer here, so this reads the
// source text, the way the other wiring tests do.

import assert from 'node:assert/strict'
import test from 'node:test'
import { readFileSync } from 'node:fs'

const source = (file) => readFileSync(new URL(`./${file}`, import.meta.url), 'utf8')

test('New chat says there is nothing to run a task on, and where the installer is', () => {
  const newchat = source('NewChat.jsx')
  // Only while the daemon is answering: an empty list from a starting daemon
  // is "not yet", not "nothing installed".
  assert.match(newchat, /connection\.state === 'connected' && !targetOffline && Boolean\(harnessList\) && !available\.length/)
  assert.match(newchat, /No App is installed on this computer yet, so a chat has nowhere to run\./)
  assert.match(newchat, /Install one from the App picker in this box/)
  // One calm line, no second control: the picker in the box is the way in.
  const row = newchat.match(/<BoxNotice open=\{!phone && connection\.state === 'connected' && !targetOffline && Boolean\(harnessList\) && !available\.length\}>([\s\S]*?)<\/BoxNotice>/)
  assert.ok(row, 'the empty state has its own line')
  assert.doesNotMatch(row[1], /</, 'the paragraph contains only text')
})

test('Discover separates never fetched from fetching, and names the next step', () => {
  const discover = source('PluginDiscover.jsx')
  assert.match(discover, /No marketplace has answered yet\./)
  assert.match(discover, /Refresh one under Marketplaces to see its plugins/)
  assert.match(discover, /<LoadingIndicator label="Reading marketplace catalogs"/)
  // The two states are distinct branches, not one line with a word swapped.
  assert.match(discover, /all\.length === 0 && !fetching\.length/)
  assert.match(discover, /all\.length === 0 && fetching\.length > 0/)
})

test('Marketplaces with none says what a marketplace adds, and that nothing is broken', () => {
  const marketplaces = source('PluginMarketplaces.jsx')
  assert.match(marketplaces, /No marketplace has been added yet\./)
  assert.match(marketplaces, /Everything under Plugins works without one/)
})
