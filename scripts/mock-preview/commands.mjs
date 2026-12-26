// The / commands a sample App has: one of each origin, and one of its own that
// only its terminal runs. Only Claude Code has /btw.

const TERMINAL = 'only works in the App\'s own terminal window'

export function sampleCommands(app) {
  return [
    { name: 'compact', description: 'Summarize the conversation to free context', kind: 'command', source: 'builtin', available: true, route: 'native' },
    { name: 'context', description: 'Show how the context window is used', kind: 'command', source: 'builtin', available: true, route: 'native' },
    { name: 'init', description: 'Write instructions for this project', kind: 'command', source: 'builtin', available: true, route: 'native' },
    { name: 'review', description: 'Review changes', kind: 'command', source: 'builtin', available: true, route: 'native', argument_hint: '[branch]' },
    app === 'claude'
      ? { name: 'btw', description: 'Ask a side question that stays out of the history', kind: 'command', source: 'builtin', available: true, route: 'native', argument_hint: '[question]' }
      : { name: 'btw', description: 'Side question', kind: 'command', source: 'builtin', available: false, route: 'refuse', why: 'needs a turn in flight to join; ask it as a message instead' },
    { name: 'theme', description: 'Change the theme', kind: 'command', source: 'builtin', available: false, route: 'refuse', why: TERMINAL },
    { name: 'release-notes', description: 'Write the notes for the next release', kind: 'command', source: 'custom', available: true, route: 'native' },
    { name: 'accessibility-pass', description: 'Check a page with the keyboard and a screen reader', kind: 'skill', source: 'harness', available: true, route: 'native' },
    { name: 'notes:jot', description: 'Save a note', kind: 'skill', source: 'plugin', plugin: 'notes', available: true, route: 'native' },
    { name: 'mcp__docs__search', description: 'Search the documentation', kind: 'command', source: 'mcp', available: true, route: 'native' },
  ]
}
