import assert from 'node:assert/strict'
import test from 'node:test'
import { buildDiagnosticsBundle, formatDiagnosticsReport } from './diagnostics.js'

test('diagnostics bundle strips sensitive keys and keeps safe operational metadata', () => {
  const bundle = buildDiagnosticsBundle({
    appVersion: '0.6.14',
    connection: { state: 'connected', token: 'secret-bearer-token' },
    sessionCount: 12,
    userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)',
    daemon: {
      daemon_version: '0.4.0',
      state_schema_version: 1,
      os: 'windows',
      arch: 'x86_64',
      token: 'leaked-token',
      api_key: 'sk-1234',
      data_dir: 'C:\\Users\\alice\\.openremote',
      counts: { sessions: 12, synced_sessions: 3, bots: 2 },
      harnesses: [
        { id: 'claude', available: true, version: '2.1.317', path: 'C:\\Users\\alice\\claude.exe' },
      ],
    },
  })

  assert.equal(bundle.product, 'RMA')
  assert.equal(bundle.console.app_version, '0.6.14')
  assert.equal(bundle.console.connection_state, 'connected')
  assert.equal(bundle.daemon.daemon_version, '0.4.0')
  assert.equal(bundle.daemon.state_schema_version, 1)
  assert.equal(bundle.daemon.harnesses[0].id, 'claude')

  const serialized = formatDiagnosticsReport({ daemon: bundle.daemon, connection: { state: 'connected' }, sessionCount: 12 })
  assert.doesNotMatch(serialized, /secret-bearer-token|leaked-token|sk-1234|C:\\Users\\alice/)
  assert.equal(bundle.daemon.token, undefined)
  assert.equal(bundle.daemon.api_key, undefined)
  assert.equal(bundle.daemon.data_dir, undefined)
  assert.equal(bundle.daemon.harnesses[0].path, undefined)
})
