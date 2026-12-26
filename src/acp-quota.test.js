import assert from 'node:assert/strict'
import test from 'node:test'
import {
  ACP_HARNESSES_FILE,
  ACP_PRESETS,
  RESERVED_APP_IDS,
  computeQuotaSnapshot,
  exportAcpConfigJson,
  formatResetCountdown,
  importAcpConfigJson,
  isReservedAppId,
  loadLocalAcpConfigs,
  parseAcpArgsText,
  parseAcpEnvText,
  quotaTone,
  saveLocalAcpConfigs,
  summarizeQuotas,
  validateAcpCommand,
  validateAcpConfig,
  validateAcpId,
} from './acp-manager.js'

function memoryStorage() {
  const map = new Map()
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
  }
}

test('built-in ACP presets match openremote-acp/src/config.rs 1:1 and all validate cleanly', () => {
  assert.equal(ACP_HARNESSES_FILE, 'acp-harnesses.json')
  assert.deepEqual(
    ACP_PRESETS.map((p) => p.id),
    ['opencode-acp', 'cursor-agent', 'copilot', 'hermes'],
  )
  for (const preset of ACP_PRESETS) {
    const res = validateAcpConfig(preset)
    assert.equal(res.ok, true, `preset ${preset.id} failed: ${res.error}`)
  }
})

test('validateAcpId rejects all reserved built-in App ids case-insensitively and bad syntax', () => {
  for (const id of RESERVED_APP_IDS) {
    assert.equal(isReservedAppId(id), true)
    assert.equal(isReservedAppId(id.toUpperCase()), true)
    assert.ok(validateAcpId(id))
  }
  assert.ok(validateAcpId(''))
  assert.ok(validateAcpId('-bad'))
  assert.ok(validateAcpId('BadCaps'))
  assert.ok(validateAcpId('has space'))
  assert.equal(validateAcpId('cursor_agent-2'), null)
})

test('validateAcpCommand enforces daemon security rules (no relative paths, traversal, flags, or colons)', () => {
  assert.equal(validateAcpCommand('opencode'), null)
  assert.equal(validateAcpCommand('/usr/local/bin/cursor-agent'), null)
  assert.equal(validateAcpCommand('C:\\Tools\\copilot.exe'), null)

  assert.ok(validateAcpCommand('./relative'))
  assert.ok(validateAcpCommand('dir/agent'))
  assert.ok(validateAcpCommand('/usr/bin/../sbin/agent'))
  assert.ok(validateAcpCommand('--flag'))
  assert.ok(validateAcpCommand('  padded  '))
  assert.ok(validateAcpCommand('bad:name'))
  assert.ok(validateAcpCommand('..'))
})

test('parseAcpArgsText and parseAcpEnvText handle quoted args and reject malformed env lines', () => {
  const args = parseAcpArgsText('acp --mode "read only" --quiet')
  assert.equal(args.ok, true)
  assert.deepEqual(args.args, ['acp', '--mode', 'read only', '--quiet'])
  assert.equal(parseAcpArgsText('acp "unclosed').ok, false)

  const env = parseAcpEnvText('# comment\nAPI_MODE=strict\nLOG_LEVEL=debug\n')
  assert.equal(env.ok, true)
  assert.deepEqual(env.env, { API_MODE: 'strict', LOG_LEVEL: 'debug' })
  assert.equal(parseAcpEnvText('NO_EQUALS_SIGN').ok, false)
  assert.equal(parseAcpEnvText('BAD KEY=1').ok, false)
})

test('JSON export/import round-trips both wrapped and bare array acp-harnesses.json formats', () => {
  const wrapped = exportAcpConfigJson([ACP_PRESETS[0], ACP_PRESETS[2]], { wrapped: true })
  const importedWrapped = importAcpConfigJson(wrapped)
  assert.equal(importedWrapped.ok, true)
  assert.equal(importedWrapped.configs.length, 2)
  assert.equal(importedWrapped.configs[1].id, 'copilot')

  const bare = exportAcpConfigJson([ACP_PRESETS[1]], { wrapped: false })
  const importedBare = importAcpConfigJson(bare)
  assert.equal(importedBare.ok, true)
  assert.equal(importedBare.configs[0].id, 'cursor-agent')

  assert.equal(importAcpConfigJson('{"harnesses":[{"id":"claude","label":"Bad","command":"claude"}]}').ok, false)
  assert.equal(importAcpConfigJson('not-json').ok, false)

  const storage = memoryStorage()
  assert.equal(saveLocalAcpConfigs(importedWrapped.configs, storage), true)
  assert.equal(loadLocalAcpConfigs(storage).length, 2)
})

test('quota helpers compute remaining %, tones, reset countdowns, and summary counts accurately', () => {
  const now = Date.UTC(2026, 5, 1, 12, 0, 0)
  assert.equal(quotaTone(65), 'ok')
  assert.equal(quotaTone(20), 'warning')
  assert.equal(quotaTone(5), 'critical')

  assert.equal(formatResetCountdown(now + 42 * 60_000, now), 'Resets in 42m')
  assert.equal(formatResetCountdown(now + (3 * 60 + 15) * 60_000, now), 'Resets in 3h 15m')
  assert.equal(formatResetCountdown(now + (26 * 60) * 60_000, now), 'Resets in 1d 2h')
  assert.equal(formatResetCountdown(now - 5000, now), 'Reset ready')
  assert.equal(formatResetCountdown(null, now), 'Reset time unavailable')

  const derived = computeQuotaSnapshot(
    {
      harness: 'claude',
      accountId: 'work',
      accountLabel: 'Work',
      windowLabel: '5h window',
      used: 85,
      limit: 100,
      resetAt: now + 90 * 60_000,
    },
    now,
  )
  assert.equal(derived.remainingPct, 15)
  assert.equal(derived.tone, 'warning')
  assert.equal(derived.needsAttention, true)
  assert.equal(derived.resetLabel, 'Resets in 1h 30m')

  const summary = summarizeQuotas(
    [
      { appId: 'claude', accountId: 'personal', accountLabel: 'Personal', remainingPct: 4, resetAt: now + 30 * 60_000 },
      { appId: 'codex', accountId: 'existing', remainingPct: 72, resetAt: now + 120 * 60_000 },
    ],
    now,
  )
  assert.equal(summary.items.length, 2)
  assert.equal(summary.attentionCount, 1)
  assert.equal(summary.lowestRemainingPct, 4)
  assert.equal(summary.items[1].accountLabel, 'App’s own sign-in')
})
