import assert from 'node:assert/strict'
import test from 'node:test'

const { harnessRows, capabilityWords, appsInventoryFor, selectedApp, selectedAppUpdate, updateCount } = await import('./harness-manager.js')

const cap = (harnesses) => ({ harnesses })
const spec = (harnessId, extra = {}) => ({
  harness_id: harnessId,
  name: harnessId,
  command: `curl -fsSL https://example.test/${harnessId} | bash`,
  source: 'official',
  needs_runtime: false,
  ...extra,
})

test('native ACP Apps do not claim a verified login from an installed binary', () => {
  const [kiro, gemini] = harnessRows(cap([{ id: 'kiro', available: true }, { id: 'gemini', available: false }]),
    [spec('gemini', { note: 'Requires npm.' })])
  assert.equal(kiro.terminalSetup, 'kiro-cli')
  assert.equal(kiro.statusLabel, 'Installed')
  assert.equal(gemini.action, 'install')
  assert.equal(gemini.detail, 'Requires npm.')
})

test('installed Kilo distinguishes a CLI install from provider setup', () => {
  const [row] = harnessRows(cap([{ id: 'kilo', available: true }]), [])
  assert.equal(row.statusLabel, 'Installed')
  assert.equal(row.canSignIn, false)
  assert.equal(row.providerSetup, true)
})

test('a harness advertises what it honors, and a missing answer stays unknown', () => {
  const caps = capabilityWords({
    honors: { effort: true, fast: false, mcp: true, plugins: false, tools: true, attachments: false },
  })
  assert.deepEqual(
    caps.map((cap) => [cap.key, cap.on]),
    [
      ['effort', true],
      ['fast', false],
      ['mcp', true],
      ['plugins', false],
      ['tools', true],
      ['attachments', false],
    ],
  )
  // An older daemon that did not send the object has not said "false".
  assert.equal(capabilityWords({}), null)
  assert.equal(capabilityWords(null), null)
})

test('the manager row carries the capability words, or null when the daemon did not say', () => {
  const [row] = harnessRows(
    cap([
      {
        id: 'grok',
        available: true,
        honors: { effort: true, fast: false, mcp: false, plugins: false, tools: false, attachments: false },
      },
    ]),
    [],
  )
  assert.equal(row.caps.length, 6)
  const [unknown] = harnessRows(cap([{ id: 'grok', available: true }]), [])
  assert.equal(unknown.caps, null)
})

test('an available signed-in harness is Ready with the daemon probe words', () => {
  const [row] = harnessRows(
    cap([{ id: 'claude', available: true, signed_in: true, version: '2.1.287', path: '/usr/local/bin/claude' }]),
    [],
  )
  assert.equal(row.statusLabel, 'Ready')
  assert.ok(row.ready)
  assert.equal(row.action, 'none')
  assert.equal(row.detail, '2.1.287 · /usr/local/bin/claude')
})

test('a response for a previous machine never becomes the selected inventory', () => {
  const inventory = { deviceId: 'server', machine: { id: 'machine-1', this_machine: true } }
  assert.equal(appsInventoryFor(inventory, 'server', true), inventory)
  assert.equal(appsInventoryFor(inventory, 'laptop', true), null)
  assert.equal(appsInventoryFor(inventory, null, true), null)
  assert.equal(appsInventoryFor(inventory, 'server', false), null)
})

test('Apps keeps the chosen app across machines, including when it needs installing', () => {
  const claude = { id: 'claude', installed: true }
  const codex = { id: 'codex', installed: false }
  assert.equal(selectedApp([claude, codex], 'codex'), codex)
  assert.equal(selectedApp([codex, claude], 'missing-plugin'), claude)
  assert.equal(selectedApp([codex], null), codex)
  assert.equal(selectedApp([], 'codex'), undefined)
})

test('account management is offered only when the installed App supports it', () => {
  const [codex, claude, grok] = harnessRows(cap([
    { id: 'codex', available: true, signed_in: false, app_accounts_supported: true },
    { id: 'claude', available: true, signed_in: true },
    { id: 'grok', available: false, app_accounts_supported: true },
  ]), [spec('grok')])
  assert.equal(codex.action, 'accounts')
  assert.equal(codex.defaultSignin, 'Not signed in')
  assert.equal(claude.action, 'none')
  assert.equal(grok.action, 'install')
  assert.equal(grok.installCommand, spec('grok').command)
})

test('every App that can have accounts manages them, and one that cannot says why', () => {
  const told = (more) => ({ supported: true, caution: null, reason: null, sign_in: 'page', key: null, identity_checked: true, models: false, usage: false, ...more })
  const [pi, grok] = harnessRows(cap([
    { id: 'pi', available: true, signed_in: true, app_accounts: told() },
    { id: 'grok', available: true, signed_in: true, app_accounts: told({ supported: false, reason: 'Update Grok to add accounts.' }) },
  ]), [])
  assert.equal(pi.action, 'accounts')
  assert.equal(pi.nativeSettings, true, 'its own settings stay')
  assert.equal(grok.action, 'none')
  assert.equal(grok.accounts.reason, 'Update Grok to add accounts.')
})

test('only an App that can suggest the next message has a switch for it', () => {
  const [claude, codex] = harnessRows(cap([
    { id: 'claude', available: true, prompt_suggestions: false },
    { id: 'codex', available: true },
  ]), [])
  assert.equal(claude.suggestions, false)
  assert.equal(codex.suggestions, null)
})

test('a signed-out harness offers sign-in only where the daemon can relay it', () => {
  const rows = harnessRows(
    cap([
      { id: 'codex', available: true, signed_in: false, path: '/usr/bin/codex' },
      { id: 'pi', available: true, signed_in: false, path: '/usr/bin/pi' },
      { id: 'opencode', available: true, signed_in: false, path: '/usr/bin/opencode' },
      { id: 'freehand', available: true, signed_in: false, path: '/usr/bin/freehand' },
      { id: 'agy', available: true, signed_in: false, path: '/usr/bin/agy' },
    ]),
    [],
  )
  assert.equal(rows[0].statusLabel, 'Not signed in')
  assert.equal(rows[0].action, 'signin')
  assert.equal(rows[0].chatGptSignIn, false)

  for (const row of [rows[1], rows[2], rows[3]]) {
    assert.equal(row.statusLabel, 'Not signed in')
    assert.equal(row.action, 'signin')
    assert.equal(row.chatGptSignIn, true)
    assert.equal(row.nativeSettings, true)
  }

  assert.equal(rows[4].statusLabel, 'Not signed in')
  assert.equal(rows[4].action, 'none')
})

test('every missing built-in App with a spec has an Install action', () => {
  const ids = ['claude', 'codex', 'grok', 'pi', 'opencode', 'agy', 'kilo', 'freehand', 'muse']
  const rows = harnessRows(
    cap(ids.map((id) => ({ id, available: false }))),
    ids.map((id) => spec(id)),
  )
  for (const row of rows) {
    assert.equal(row.statusLabel, 'Not installed')
    assert.equal(row.action, 'install')
    assert.equal(row.detail, null)
  }
})

test('a spec that needs a runtime waits for the go-ahead', () => {
  const [pi, opencode] = harnessRows(
    cap([
      { id: 'pi', available: false },
      { id: 'opencode', available: false },
    ]),
    [spec('pi', { needs_runtime: true }), spec('opencode', { source: 'release', note: 'Unpacks its release.' })],
  )
  assert.equal(pi.action, 'install-runtime')
  assert.equal(opencode.action, 'install')
  assert.equal(opencode.detail, null)
})

test('the machine can report an install started by another controller', () => {
  const [row] = harnessRows(cap([{ id: 'pi', available: false }]), [spec('pi', { installing: true })])
  assert.equal(row.installing, true)
  assert.equal(row.statusLabel, 'Installing…')
})

test('a missing harness with no spec says so, once the machine has answered', () => {
  const [row] = harnessRows(cap([{ id: 'claude', available: false }]), [])
  assert.equal(row.action, 'none')
  assert.equal(row.detail, 'No installer for this platform.')
  assert.equal(row.detailKind, 'note')
})

test('while the machines list has not answered, a missing row stays quiet', () => {
  const [row] = harnessRows(cap([{ id: 'grok', available: false }]), null)
  assert.equal(row.action, 'none')
  assert.equal(row.detail, null)
})

test('a plugin harness is named by the daemon and rows like a built-in one', () => {
  const [row] = harnessRows(
    cap([
      {
        id: 'sample',
        name: 'Sample',
        plugin: 'sample@local',
        available: true,
        signed_in: true,
        version: '0.2.35',
      },
    ]),
    [],
  )
  assert.equal(row.name, 'Sample')
  assert.equal(row.statusLabel, 'Ready')
  assert.equal(row.detail, '0.2.35')
})

test('the daemon\'s reason a harness is unusable is the row\'s detail', () => {
  // A harness the daemon reports with a problem is not usable, and the
  // sentence it sent says why: "not installed" alone would leave the person
  // guessing at a missing CLI or an API this build does not speak.
  const [row] = harnessRows(
    cap([{ id: 'sample', name: 'Sample', available: false, problem: 'Sample CLI not found' }]),
    [],
  )
  assert.equal(row.name, 'Sample')
  assert.equal(row.statusLabel, 'Not installed')
  assert.equal(row.detail, 'Sample CLI not found')
  assert.equal(row.detailKind, 'note')
  assert.equal(row.action, 'none')
})

test('a problem does not take away a missing harness\'s install button', () => {
  const [row] = harnessRows(
    cap([{ id: 'claude', available: false, problem: 'The claude CLI is not on this computer.' }]),
    [spec('claude')],
  )
  assert.equal(row.action, 'install')
  assert.equal(row.detail, 'The claude CLI is not on this computer.')
  assert.equal(row.detailKind, 'note')
})

test('Codex can be chosen only where the ChatGPT app has one too', () => {
  const codexRow = (codex_installs) => harnessRows(cap([{ id: 'codex', available: true, version: '2.0.0', codex_installs }]), [])[0].codex
  const app = { kind: 'desktop_app', version: '2.0.0', in_use: true }
  const cli = { kind: 'cli', version: '1.0.0', in_use: false }
  // One Codex, or a machine that does not know of the choice.
  assert.equal(codexRow(undefined), null)

  const both = codexRow({ chosen: null, found: [app, cli] })
  assert.equal(both.inUse, 'desktop_app')
  assert.equal(both.source, 'ChatGPT app')
  assert.equal(both.note, null)
  assert.deepEqual(both.items.map((item) => [item.id, item.detail, item.disabled]), [
    ['desktop_app', '2.0.0, updates with the app', false],
    ['cli', '1.0.0', false],
  ])

  const alone = codexRow({ chosen: null, found: [app] })
  assert.deepEqual(alone.items[1], { id: 'cli', name: 'Codex CLI', detail: 'Not installed. Choose it to install.', missing: true })
})

test('a chosen Codex that is not in use says why', () => {
  const choice = (chosen, found) => harnessRows(cap([{ id: 'codex', available: true, codex_installs: { chosen, found } }]), [])[0].codex
  const refused = { version: null, in_use: false, problem: 'Windows won’t let RMA run it' }
  const app = choice('desktop_app', [{ kind: 'desktop_app', ...refused }, { kind: 'cli', version: '1.0.0', in_use: true }])
  assert.equal(app.note, 'The ChatGPT app you chose can’t run, so RMA uses the Codex CLI.')
  assert.equal(app.items[0].disabled, true)
  assert.equal(app.items[0].detail, 'Windows won’t let RMA run it')
  const gone = choice('cli', [{ kind: 'desktop_app', version: '2.0.0', in_use: true }])
  assert.equal(gone.note, 'The Codex CLI you chose isn’t installed, so RMA uses the ChatGPT app.')
  // Not chosen, only passed over: the menu says it, and no line is needed.
  assert.equal(choice(null, [{ kind: 'desktop_app', ...refused }, { kind: 'cli', version: '1.0.0', in_use: true }]).note, null)
})

test('an empty problem is no problem', () => {
  const [row] = harnessRows(cap([{ id: 'claude', available: false, problem: '   ' }]), [])
  assert.equal(row.detail, 'No installer for this platform.')
})

test('installed built-in rows surface version and update metadata cleanly', () => {
  const rows = harnessRows(
    cap([
      {
        id: 'codex',
        available: true,
        signed_in: true,
        version: '0.167.0',
        latest_version: '0.177.4',
        update_available: true,
        updating: false,
        update_command: 'codex update',
        path: '/usr/bin/codex',
      },
      {
        id: 'claude',
        available: true,
        signed_in: true,
        version: '2.1.346',
        latest_version: '2.1.346',
        update_available: false,
        updating: false,
        update_command: 'claude update',
        path: '/usr/bin/claude',
      },
    ]),
    [],
  )
  assert.equal(rows[0].version, '0.167.0')
  assert.equal(rows[0].latestVersion, '0.177.4')
  assert.equal(rows[0].updateAvailable, true)
  assert.equal(rows[0].canUpdate, true)
  assert.equal(rows[0].updateCommand, 'codex update')
  assert.equal(rows[1].updateAvailable, false)
  assert.equal(rows[1].canUpdate, true)
  assert.equal(updateCount(rows), 1)
})

test('selectedAppUpdate reports only the selected app when outdated and tracks dismissed versions', () => {
  const outdatedCodex = {
    id: 'codex',
    available: true,
    version: '0.167.0',
    latest_version: '0.177.4',
    update_available: true,
    update_command: 'codex update',
  }
  const currentClaude = {
    id: 'claude',
    available: true,
    version: '2.1.346',
    latest_version: '2.1.346',
    update_available: false,
    update_command: 'claude update',
  }
  assert.equal(selectedAppUpdate(currentClaude), null)
  assert.equal(selectedAppUpdate({ ...outdatedCodex, available: false }), null)

  const info = selectedAppUpdate(outdatedCodex, new Set(), 'pc-1')
  assert.deepEqual(info, {
    id: 'codex',
    name: 'Codex',
    version: '0.167.0',
    latestVersion: '0.177.4',
    updating: false,
    canUpdate: true,
    dismissKey: 'pc-1:codex:0.177.4',
  })
  assert.equal(selectedAppUpdate(outdatedCodex, new Set([info.dismissKey]), 'pc-1'), null)
  // A newer release resurfaces even after an earlier version was dismissed.
  const newer = selectedAppUpdate({ ...outdatedCodex, latest_version: '0.178.0' }, new Set([info.dismissKey]), 'pc-1')
  assert.equal(newer.latestVersion, '0.178.0')
})
