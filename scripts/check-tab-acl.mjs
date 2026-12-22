// Guards the one capability line that keeps the app's own commands out of
// the pages the built-in browser loads. A capability scoped by window
// instead of by webview hands every tab in that window the whole command
// list, and `daemon_info` carries the daemon's bearer token.
//
// The invariant: a capability that is not phone-only is scoped by webview
// name only, never by window, and only to one of the console's own trusted
// webview scopes: "main" (default.json) or "chat-win-*" (chat-window.json,
// standalone pop-out chat windows that host no built-in browser tabs).
// Built-in browser tabs are labeled "tab-<n>" inside the main window, so
// neither scope can ever match a tab webview. Desktop overlays use their own
// ovl-* scope: event listening for all, anything more for one kind by name.
// The phone app has one window and no tabs, so a window scope there is
// not a widening and its capability is exempt.
//
// If a tab ever genuinely needs its own capability, add it here on
// purpose, with the permissions that tab needs and no app command among
// them - do not widen this one.
//
// A capability can also be declared inline in the app config, in
// `app.security.capabilities`: it is not a file anyone reads as a
// capability, and nothing stops that one carrying "windows" either. The
// same rules judge it here.
//
// The other direction, added after a command was written into two files by
// hand with nothing to fail when the next one lands in only one of them: a
// command declared in `build.rs` and granted by no capability is refused at
// runtime, which the user meets as a button that does nothing. So every
// command in the shell's list must be granted somewhere. "Somewhere" is the
// union of the capability files and the inline ones: `open_url` is granted by
// the phone's file and deliberately not by the console's, and a check that
// read a single file would call that correct tree a failure.
//
// Shell feature blocks (docs/shell-features.md) add a third part. A feature's
// commands are listed in `src-tauri/features/<id>.json` rather than in
// `build.rs`, so the declared list is `build.rs` plus every manifest, and each
// manifest command must be granted exactly once, by the feature's own
// capability `capabilities/feature-<id>.json`, scoped to the console's "main"
// webview (the phone's included: a feature capability never takes a window
// scope), on the platforms its manifest names, carrying no other app command.
// And each must be registered in the "feature commands" block of the
// `generate_handler!` list that runs it (desktop.rs, or the Android handler in
// mobile.rs), a block that holds nothing else: a command declared and granted
// but never registered is refused at runtime just the same.
//
// What the two halves prove between them: every grant is scoped to the
// console's webview, and every declared command is granted by at least one
// capability. What neither proves: that a grant is not wider than the command
// needs, that the console only calls commands declared here (both halves read
// the shell's declaration, not the call sites), or that the Rust side of a
// command does what its name promises.
//
// Usage: node scripts/check-tab-acl.mjs [--root <dir>] [--self-test]
//
// `--root` exists so the check can be pointed at a copy of the tree and its
// exit code watched; the self-test below does that rather than trusting that
// a function returning failures would have printed them.
import { spawnSync } from 'node:child_process'
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

// Rooted at this file, not at the working directory: the self-test runs the
// same check against a copy of the tree, and a path it changes has to be the
// copy's path.
const repo = fileURLToPath(new URL('..', import.meta.url))
const CAPS = 'src-tauri/capabilities'
const CONF = 'src-tauri/tauri.conf.json'
const BUILD = 'src-tauri/build.rs'
const FEATURES = 'src-tauri/features'
// The handler list each manifest platform is registered in.
const HANDLERS = new Map([
  ['desktop', 'src-tauri/src/desktop.rs'],
  ['mobile', 'src-tauri/src/mobile.rs'],
])
// Test-only manifests and capabilities the self-test installs in its copy.
const FIXTURES = 'scripts/fixtures/shell-features'
const BLOCK_START = '// ---- feature commands ----'
const BLOCK_END = '// ---- end feature commands ----'
const DESKTOP = ['windows', 'linux', 'macOS']
const PHONE = ['android', 'iOS']
// A manifest's platform, as the Tauri platforms its capability must name and
// the handler lists its commands must be registered in.
const PLATFORMS = new Map([
  ['desktop', { platforms: DESKTOP, handlers: ['desktop'] }],
  ['mobile', { platforms: PHONE, handlers: ['mobile'] }],
  ['all', { platforms: [...DESKTOP, ...PHONE], handlers: ['desktop', 'mobile'] }],
])
const phone = new Set(['android', 'iOS'])
// The console's capability, by the name this project reviews it under. The
// loop below judges only the files that are there, so a directory that still
// holds the phone's file passes here while the console's own has gone: the
// invariant holds over nothing, every command the console invokes is refused
// at runtime, and this guard prints ok.
const console_capability = 'default.json'
const OVERLAY_BASE = ['core:event:allow-listen', 'core:event:allow-unlisten']
const popout_capability = 'chat-window.json'
const ALLOWED_WEBVIEW_SCOPES = new Map([
  ['default', 'main'],
  ['chat-window', 'chat-win-*'],
])

// One capability, from either place it can be declared.
function judge(cap, where, failures) {
  const platforms = Array.isArray(cap.platforms) ? cap.platforms : []
  if (Array.isArray(cap.permissions) && cap.permissions.some((entry) => {
    const id = typeof entry === 'string' ? entry : entry?.identifier
    return typeof id === 'string' && id.startsWith('global-shortcut:')
  })) {
    failures.push(`${where}: native global shortcut plugin permissions are not granted; use the validated main-webview commands`)
  }
  // Overlay windows (ovl-<kind>) run the console's own page, so they are
  // trusted but narrow: every one may listen for events, and anything more is
  // granted to a single kind by name.
  const localDesktop =
    !('windows' in cap) && !('remote' in cap) && cap.local !== false &&
    platforms.length === DESKTOP.length && DESKTOP.every((platform) => platforms.includes(platform))
  const scopedTo = (label) => localDesktop && JSON.stringify(cap.webviews) === JSON.stringify([label])
  if (cap.identifier === 'overlay') {
    if (!scopedTo('ovl-*')) failures.push(`${where}: overlay capability is local desktop webviews only`)
    if (!Array.isArray(cap.permissions) || cap.permissions.some((entry) => !OVERLAY_BASE.includes(entry))) {
      failures.push(`${where}: every overlay may only listen for events`)
    }
    return
  }
  const overlayKind = /^overlay-(.+)$/.exec(cap.identifier ?? '')?.[1]
  if (overlayKind !== undefined) {
    if (!scopedTo(`ovl-${overlayKind}`)) {
      failures.push(`${where}: an overlay kind's capability holds grants for ovl-${overlayKind} alone, on local desktop webviews`)
    }
    return
  }
  const featureId = /^feature-(.+)$/.exec(cap.identifier ?? '')?.[1]
  if (featureId !== undefined && scopedTo(`ovl-${featureId}`)) return
  const phoneOnly = platforms.length > 0 && platforms.every((platform) => phone.has(platform))
  if (phoneOnly) return

  if ('windows' in cap) {
    failures.push(
      `${where}: scoped by window (${JSON.stringify(cap.windows)}), and the browser's tabs share that window with the console; scope it with "webviews" instead`,
    )
  }

  const expected = ALLOWED_WEBVIEW_SCOPES.get(cap.identifier) ?? 'main'
  const webviews = cap.webviews
  const ok = Array.isArray(webviews) && webviews.length === 1 && webviews[0] === expected
  if (!ok) {
    failures.push(
      `${where}: webviews is ${JSON.stringify(webviews)}, not [${JSON.stringify(expected)}]; only trusted console webviews may hold these permissions`,
    )
  }
}

// The app command permissions one capability carries. Plugin permissions
// (`core:default`, `dialog:allow-open`) are not app commands and are left to
// the plugin that owns them.
function appGrants(cap) {
  const permissions = Array.isArray(cap.permissions) ? cap.permissions : []
  return permissions.filter((permission) => typeof permission === 'string' && permission.startsWith('allow-'))
}

// Every grant, with each place that makes it: a feature command must be
// granted exactly once, so the count matters as well as the presence.
function collect(cap, where, granted) {
  for (const permission of appGrants(cap)) {
    const places = granted.get(permission) ?? []
    places.push(where)
    granted.set(permission, places)
  }
}

// Tauri turns a command name into its permission identifier this way:
// `browser_open_external` is granted by `allow-browser-open-external`.
function grantFor(command) {
  return `allow-${command.replace(/_/g, '-')}`
}

// The command names the shell declares in `build.rs`. Without the manifest
// Tauri does not check an app command against any capability at all, so this
// list is the complete set of commands that can be granted or refused.
function declared(root, failures) {
  const path = join(root, BUILD)
  let source
  try {
    source = readFileSync(path, 'utf8')
  } catch (err) {
    failures.push(`${path}: cannot be read: ${err.message}`)
    return []
  }
  const block = source.match(/const\s+COMMANDS\s*:\s*&\[&str\]\s*=\s*&\[([\s\S]*?)\]/, '')
  if (block === null) {
    failures.push(
      `${path}: no "const COMMANDS: &[&str] = &[...]" block, so the commands the app declares cannot be read and this check judges nothing`,
    )
    return []
  }
  const commands = [...block[1].matchAll(/"([^"]+)"/g)].map((match) => match[1])
  if (commands.length === 0) {
    failures.push(`${path}: declares no command, so there is nothing to grant and this check judges nothing`)
  }
  return commands
}

// The same id and command rules `build_features.rs` applies.
const FEATURE_ID = /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/
const COMMAND_NAME = /^[a-z][a-z0-9]*(_[a-z0-9]+)*$/

// The feature manifests, `src-tauri/features/<id>.json`, each judged for shape.
// A missing folder is no features. A manifest that fails its shape is reported
// and left out, so one bad file does not hide what the others get wrong.
function manifests(root, failures) {
  const dir = join(root, FEATURES)
  let names
  try {
    names = readdirSync(dir)
      .filter((name) => name.endsWith('.json'))
      .sort()
  } catch (err) {
    if (err.code === 'ENOENT') return []
    failures.push(`${dir}: cannot be read: ${err.message}`)
    return []
  }
  const found = []
  for (const name of names) {
    const path = join(dir, name)
    const id = name.slice(0, -'.json'.length)
    if (!FEATURE_ID.test(id)) {
      failures.push(`${path}: "${id}" is not a feature id (lowercase letters, digits and single hyphens, starting with a letter)`)
      continue
    }
    let manifest
    try {
      // Windows editors may save a byte order mark; build.rs skips it too.
      manifest = JSON.parse(readFileSync(path, 'utf8').replace(/^\uFEFF/, ''))
    } catch (err) {
      failures.push(`${path}: does not parse: ${err.message}`)
      continue
    }
    if (!manifest || typeof manifest !== 'object' || Array.isArray(manifest)) {
      failures.push(`${path}: is not an object`)
      continue
    }
    const unknown = Object.keys(manifest).filter((key) => key !== 'commands' && key !== 'platform')
    if (unknown.length > 0) {
      failures.push(`${path}: unknown key "${unknown[0]}"; a manifest has "commands" and "platform" only`)
      continue
    }
    const { commands, platform } = manifest
    if (!Array.isArray(commands) || commands.length === 0) {
      failures.push(`${path}: needs a "commands" list with at least one command`)
      continue
    }
    const bad = commands.find((command) => typeof command !== 'string' || !COMMAND_NAME.test(command))
    if (bad !== undefined) {
      failures.push(`${path}: ${JSON.stringify(bad)} is not a command name (snake case, starting with a letter)`)
      continue
    }
    const twice = commands.find((command, i) => commands.indexOf(command) !== i)
    if (twice !== undefined) {
      failures.push(`${path}: lists "${twice}" twice`)
      continue
    }
    if (!PLATFORMS.has(platform)) {
      failures.push(`${path}: platform ${JSON.stringify(platform)} is not one of ${JSON.stringify([...PLATFORMS.keys()])}`)
      continue
    }
    found.push({ id, path, commands, platform, module: id.replace(/-/g, '_') })
  }
  return found
}

// The entries of one handler list's "feature commands" block, as
// `<module>::<command>`, or null when the block is not there to append to.
function handlerBlock(root, platform, failures) {
  const path = join(root, HANDLERS.get(platform))
  let source
  try {
    source = readFileSync(path, 'utf8')
  } catch (err) {
    failures.push(`${path}: cannot be read: ${err.message}`)
    return null
  }
  const start = source.indexOf(BLOCK_START)
  const end = source.indexOf(BLOCK_END)
  const once =
    start !== -1 &&
    end > start &&
    source.indexOf(BLOCK_START, start + 1) === -1 &&
    source.indexOf(BLOCK_END, end + 1) === -1
  if (!once) {
    failures.push(
      `${path}: needs one "${BLOCK_START}" ... "${BLOCK_END}" block inside generate_handler!, where ${platform} features register their commands`,
    )
    return null
  }
  const entries = []
  const body = source.slice(start + BLOCK_START.length, end)
  for (const line of body.split(/\r?\n/)) {
    const code = line.replace(/\/\/.*$/, '')
    for (const item of code.split(',')) {
      const entry = item.trim()
      if (entry === '') continue
      const match = entry.match(/^crate::features::([a-z][a-z0-9_]*)::([a-z][a-z0-9_]*)$/)
      if (match === null) {
        failures.push(
          `${path}: "${entry}" is in the feature commands block; only crate::features::<module>::<command> entries go there`,
        )
        continue
      }
      entries.push(`${match[1]}::${match[2]}`)
    }
  }
  return entries
}

// Each manifest against its capability, the grants and the handler blocks.
function checkFeatures(root, features, caps, granted, failures) {
  const dir = join(root, CAPS)
  for (const feature of features) {
    const name = `feature-${feature.id}.json`
    const path = join(dir, name)
    const cap = caps.get(name)
    const wanted = feature.commands.map(grantFor)
    if (cap === undefined) {
      failures.push(`${path}: missing; ${feature.path} lists commands and they are granted by that file alone`)
    } else {
      if (cap.identifier !== `feature-${feature.id}`) {
        failures.push(`${path}: identifier is ${JSON.stringify(cap.identifier)}, not "feature-${feature.id}"`)
      }
      if ('windows' in cap) {
        failures.push(`${path}: scoped by window (${JSON.stringify(cap.windows)}); a feature capability is scoped with "webviews": ["main"] alone`)
      }
      const webviews = cap.webviews
      const owners = ['main', `ovl-${feature.id}`]
      if (!Array.isArray(webviews) || webviews.length !== 1 || !owners.includes(webviews[0])) {
        failures.push(`${path}: webviews is ${JSON.stringify(webviews)}, not ["main"] or ["ovl-${feature.id}"]; feature commands are for the console or the feature's own overlay`)
      }
      const expected = PLATFORMS.get(feature.platform).platforms
      const platforms = Array.isArray(cap.platforms) ? [...cap.platforms].sort() : cap.platforms
      if (JSON.stringify(platforms) !== JSON.stringify([...expected].sort())) {
        failures.push(
          `${path}: platforms is ${JSON.stringify(cap.platforms)}, not ${JSON.stringify(expected)} as the manifest's "${feature.platform}" says`,
        )
      }
      const grants = appGrants(cap)
      for (const grant of grants) {
        if (!wanted.includes(grant)) {
          failures.push(`${path}: grants "${grant}", which is not one of ${feature.path}'s commands; a feature capability carries its own commands only`)
        }
      }
      for (const grant of wanted) {
        if (!grants.includes(grant)) failures.push(`${path}: does not grant "${grant}", which ${feature.path} lists`)
      }
    }
    for (const grant of wanted) {
      const places = granted.get(grant) ?? []
      if (places.length > 1) {
        failures.push(
          `${feature.path}: "${grant}" is granted ${places.length} times (${places.join(', ')}); a feature command is granted once, by ${name}`,
        )
      }
    }
  }

  // A feature capability with no manifest grants commands nobody declares.
  const ids = new Set(features.map((feature) => feature.id))
  for (const name of caps.keys()) {
    const match = name.match(/^feature-(.+)\.json$/)
    if (match && !ids.has(match[1])) {
      failures.push(`${join(dir, name)}: no manifest ${join(root, FEATURES, `${match[1]}.json`)} declares this feature`)
    }
  }

  // Every command registered in the block of each handler list that runs it,
  // and nothing else there.
  for (const platform of HANDLERS.keys()) {
    const entries = handlerBlock(root, platform, failures)
    if (entries === null) continue
    const path = join(root, HANDLERS.get(platform))
    const expected = new Set()
    for (const feature of features) {
      if (!PLATFORMS.get(feature.platform).handlers.includes(platform)) continue
      for (const command of feature.commands) expected.add(`${feature.module}::${command}`)
    }
    for (const entry of expected) {
      if (!entries.includes(entry)) {
        failures.push(`${path}: the feature commands block does not register crate::features::${entry}; its invoke is refused at runtime`)
      }
    }
    for (const [i, entry] of entries.entries()) {
      if (entries.indexOf(entry) !== i) {
        failures.push(`${path}: the feature commands block registers crate::features::${entry} twice`)
      } else if (!expected.has(entry)) {
        failures.push(
          `${path}: the feature commands block registers crate::features::${entry}, which no ${platform === 'desktop' ? 'desktop or all' : 'mobile or all'} manifest lists`,
        )
      }
    }
  }
}

function checkAt(root) {
  const failures = []
  const dir = join(root, CAPS)
  const granted = new Map()
  const caps = new Map()

  let names = []
  try {
    names = readdirSync(dir)
      .filter((name) => name.endsWith('.json'))
      .sort()
  } catch (err) {
    failures.push(`${dir}: cannot be read: ${err.message}`)
  }
  if (names.length === 0 && failures.length === 0) {
    failures.push(`${dir}: holds no capability file, so the console's commands have no ACL at all`)
  }
  if (names.length > 0 && !names.includes(console_capability)) {
    failures.push(
      `${join(dir, console_capability)}: missing; the console's commands are granted by that file alone, so deleting, moving or renaming it leaves every invoke refused with this guard still green`,
    )
  }

  for (const name of names) {
    const path = join(dir, name)
    let cap
    try {
      cap = JSON.parse(readFileSync(path, 'utf8'))
    } catch (err) {
      failures.push(`${path}: does not parse: ${err.message}`)
      continue
    }
    judge(cap, path, failures)
    collect(cap, path, granted)
    caps.set(name, cap)
    if (typeof cap.identifier === 'string' && cap.identifier.startsWith('feature-') && name !== `${cap.identifier}.json`) {
      failures.push(`${path}: identifier "${cap.identifier}" belongs in ${cap.identifier}.json; a feature capability is named for its feature`)
    }
  }

  // The same invariant for the ones the app config can declare inline. Their
  // grants count too: a command granted there is granted.
  const conf = join(root, CONF)
  let inline = []
  try {
    const parsed = JSON.parse(readFileSync(conf, 'utf8'))
    const list = parsed?.app?.security?.capabilities
    if (list === undefined) {
      inline = []
    } else if (!Array.isArray(list)) {
      failures.push(`${conf}: app.security.capabilities is not a list; it cannot be read as one`)
    } else {
      inline = list
    }
  } catch (err) {
    failures.push(`${conf}: cannot be read: ${err.message}`)
  }
  for (const [i, entry] of inline.entries()) {
    // A name points at a file in the directory above, which is judged there.
    if (typeof entry === 'string') continue
    if (!entry || typeof entry !== 'object') {
      failures.push(`${conf}: app.security.capabilities[${i}] is ${JSON.stringify(entry)}, not a name or a capability`)
      continue
    }
    const label = entry.identifier ? ` (${entry.identifier})` : ''
    const where = `${conf}: inline capability ${i + 1}${label}`
    judge(entry, where, failures)
    collect(entry, where, granted)
    if (typeof entry.identifier === 'string' && entry.identifier.startsWith('feature-')) {
      failures.push(`${where}: a feature capability is a file, ${join(dir, `${entry.identifier}.json`)}, never inline`)
    }
  }

  // The declared commands: the shell's own in build.rs, then every feature
  // manifest's. A command is declared in one place.
  const shell = declared(root, failures)
  const features = manifests(root, failures)
  const commands = [...shell]
  for (const feature of features) {
    for (const command of feature.commands) {
      if (shell.includes(command)) {
        failures.push(`${feature.path}: "${command}" is already in ${join(root, BUILD)} COMMANDS; a command is declared in one place`)
      } else if (commands.includes(command)) {
        const other = features.find((each) => each !== feature && each.commands.includes(command))
        failures.push(`${feature.path}: "${command}" is already declared by ${other?.path}`)
      } else {
        commands.push(command)
      }
    }
  }
  checkFeatures(root, features, caps, granted, failures)

  // Now the other direction: every declared command, against every grant.
  const missing = []
  for (const command of commands) {
    const wanted = grantFor(command)
    if (granted.has(wanted)) continue
    missing.push(command)
    const feature = features.find((each) => each.commands.includes(command))
    failures.push(
      feature
        ? `${feature.path}: declares command "${command}" and no capability grants "${wanted}"; the console's invoke of it is refused at runtime, so add that permission to ${join(dir, `feature-${feature.id}.json`)}`
        : `${join(root, BUILD)}: declares command "${command}" and no capability grants "${wanted}"; the console's invoke of it is refused at runtime, so add that permission to ${join(dir, console_capability)} (or to the phone's file when the command is phone-only)`,
    )
  }

  return { failures, names, commands, features, granted, missing }
}

// Proof that the checks can fail, run against a copy of the tree so a mistake
// here cannot leave the real files changed: the copy passes as it stands,
// adding a declared command with no grant turns it red, and dropping a grant
// that every capability carried turns it red. The `open_url` assertion is the
// union rule made executable: that permission lives in the phone's file alone,
// and the copy still passes.
//
// The feature half installs the test-only manifests and capabilities from
// scripts/fixtures/shell-features (one desktop, one mobile and one all-platform
// feature) with their commands in the handler blocks, proves that copy passes,
// and then breaks it one rule at a time.
function selfTest() {
  const scratch = mkdtempSync(join(tmpdir(), 'openremote-acl-'))
  const jsonIn = (dir) => {
    try {
      return readdirSync(join(repo, dir))
        .filter((name) => name.endsWith('.json'))
        .map((name) => join(dir, name))
    } catch (err) {
      if (err.code === 'ENOENT') return []
      throw err
    }
  }
  const files = [BUILD, CONF, ...HANDLERS.values(), ...jsonIn(CAPS), ...jsonIn(FEATURES)]
  const bodies = new Map(files.map((file) => [file, readFileSync(join(repo, file), 'utf8')]))

  // The fixtures, at the paths they take in the copy, and the handler lines
  // their manifests call for, appended to each block as a track would.
  const fixtures = new Map()
  for (const [from, to] of [
    [join(FIXTURES, 'features'), FEATURES],
    [join(FIXTURES, 'capabilities'), CAPS],
  ]) {
    for (const name of readdirSync(join(repo, from)).filter((each) => each.endsWith('.json'))) {
      fixtures.set(join(to, name), readFileSync(join(repo, from, name), 'utf8'))
    }
  }
  // join() spells paths the platform's way, so prefixes are compared in it.
  const featuresDir = join(FEATURES)
  const sampleManifests = [...fixtures]
    .filter(([file]) => file.startsWith(featuresDir))
    .map(([file, body]) => ({ id: file.slice(featuresDir.length + 1, -'.json'.length), ...JSON.parse(body) }))
  for (const [platform, file] of HANDLERS) {
    const lines = sampleManifests
      .filter((manifest) => PLATFORMS.get(manifest.platform).handlers.includes(platform))
      .flatMap((manifest) => manifest.commands.map((command) => `crate::features::${manifest.id.replace(/-/g, '_')}::${command},`))
    fixtures.set(file, appendToBlock(bodies.get(file), lines))
  }

  // Back to the tree as it is, with the fixtures installed or not.
  const reset = (withFeatures = false) => {
    rmSync(scratch, { recursive: true, force: true })
    const all = withFeatures ? new Map([...bodies, ...fixtures]) : bodies
    for (const [file, body] of all) {
      const path = join(scratch, file)
      mkdirSync(dirname(path), { recursive: true })
      writeFileSync(path, body)
    }
  }
  const read = (file) => readFileSync(join(scratch, file), 'utf8')
  const write = (file, body) => writeFileSync(join(scratch, file), body)
  const edit = (file, change) => {
    const value = JSON.parse(read(file))
    change(value)
    write(file, `${JSON.stringify(value, null, 2)}\n`)
  }
  // The same script, as a process, against the copy: the exit code is the
  // thing every gate reads, so the exit code is the thing proved here.
  const runOn = (root) =>
    spawnSync(process.execPath, [fileURLToPath(import.meta.url), '--root', root], { stdio: 'ignore' })
  const results = []
  const expect = (what, condition, detail) => results.push({ what, ok: Boolean(condition), detail })
  // One broken variant of the copy with the fixtures in: red, and red for the
  // reason named.
  const red = (what, breakIt, reason) => {
    reset(true)
    breakIt()
    const { failures } = checkAt(scratch)
    expect(what, failures.some((line) => line.includes(reason)), failures.join('; ') || 'it passed')
  }

  reset()
  const clean = checkAt(scratch)
  expect('the copy of the tree passes', clean.failures.length === 0, clean.failures.join('; '))
  const grantsOpenUrl = files
    .filter((file) => file.endsWith('.json') && file.startsWith(join(CAPS)))
    .filter((file) => bodies.get(file).includes('"allow-open-url"'))
  expect(
    'the union, not one file: a command granted by the phone file alone still counts',
    grantsOpenUrl.length === 1 && clean.missing.length === 0,
    `granted by ${JSON.stringify(grantsOpenUrl)}`,
  )

  const ghost = () =>
    write(BUILD, bodies.get(BUILD).replace('const COMMANDS: &[&str] = &[', 'const COMMANDS: &[&str] = &[\n    "ghost_command",'))
  reset()
  ghost()
  const declaredOnly = checkAt(scratch)
  expect(
    'a declared command granted nowhere turns it red',
    declaredOnly.missing.length === 1 &&
      declaredOnly.missing[0] === 'ghost_command' &&
      declaredOnly.failures.some((line) => line.includes('allow-ghost-command')),
    declaredOnly.failures.join('; '),
  )

  reset()
  for (const file of [join(CAPS, console_capability), join(CAPS, popout_capability), join(CAPS, 'mobile.json')]) {
    edit(file, (cap) => {
      cap.permissions = cap.permissions.filter((permission) => permission !== 'allow-daemon-info')
    })
  }
  const everyGrantGone = checkAt(scratch)
  expect(
    'a command whose grant is removed from every capability turns it red',
    everyGrantGone.missing.includes('daemon_info') &&
      everyGrantGone.failures.some((line) => line.includes('allow-daemon-info')),
    everyGrantGone.failures.join('; '),
  )

  reset()
  edit(join(CAPS, popout_capability), (cap) => {
    cap.webviews = ['*']
  })
  const widenedPopout = checkAt(scratch)
  expect(
    'widening chat-window webviews to a wildcard turns it red',
    widenedPopout.failures.some((line) => line.includes('chat-win-*')),
    widenedPopout.failures.join('; '),
  )

  reset()
  const cleanExit = runOn(scratch)
  expect('a clean copy exits 0', cleanExit.status === 0, `exit ${cleanExit.status}`)

  ghost()
  const redExit = runOn(scratch)
  expect('a copy with an ungranted command exits non-zero', redExit.status !== 0, `exit ${redExit.status}`)

  const overlay = (change) => write(join(CAPS, 'overlay.json'), JSON.stringify({
    identifier: 'overlay', webviews: ['ovl-*'], platforms: DESKTOP, permissions: [], ...change,
  }))
  red(
    'an overlay with daemon credentials turns it red',
    () => overlay({ permissions: ['allow-daemon-info'] }),
    'every overlay may only listen for events',
  )
  const kindCap = (name, change) => write(join(CAPS, name), JSON.stringify({
    identifier: name.slice(0, -'.json'.length), webviews: ['ovl-fixture'], platforms: DESKTOP,
    permissions: ['allow-daemon-info'], ...change,
  }))
  reset()
  kindCap('overlay-fixture.json')
  const oneKind = checkAt(scratch)
  expect('one overlay kind may hold its own grants', oneKind.failures.length === 0, oneKind.failures.join('; '))
  for (const [what, change] of [
    ['every overlay', { webviews: ['ovl-*'] }],
    ['the browser tabs', { webviews: ['ovl-fixture', 'tab-*'] }],
    ['another overlay kind', { webviews: ['ovl-other'] }],
    ['a phone', { platforms: ['android'] }],
    ['a remote page', { remote: { urls: ['https://example.test'] } }],
  ]) {
    red(
      `an overlay kind's grants reaching ${what} turn it red`,
      () => kindCap('overlay-fixture.json', change),
      'holds grants for ovl-fixture alone',
    )
  }
  reset(true)
  edit(join(CAPS, 'feature-sample.json'), (cap) => {
    cap.webviews = ['ovl-sample']
  })
  const overlayFeature = checkAt(scratch)
  expect("a feature may give its commands to its own overlay instead", overlayFeature.failures.length === 0, overlayFeature.failures.join('; '))
  red(
    "a feature capability handed to another feature's overlay turns it red",
    () => edit(join(CAPS, 'feature-sample.json'), (cap) => {
      cap.webviews = ['ovl-sample-all']
    }),
    'not ["main"]',
  )
  red(
    'a phone platform cannot excuse a remote overlay grant',
    () => overlay({ platforms: ['android'], remote: { urls: ['https://example.test'] } }),
    'overlay capability is local desktop webviews only',
  )
  red(
    'a raw global shortcut plugin grant turns it red',
    () => edit(join(CAPS, console_capability), (cap) => cap.permissions.push('global-shortcut:allow-register')),
    'native global shortcut plugin permissions are not granted',
  )

  // Shell feature blocks.
  reset(true)
  const withFeatures = checkAt(scratch)
  const sampleCommands = sampleManifests.flatMap((manifest) => manifest.commands)
  expect(
    'the fixture features (desktop, mobile, all) pass with their commands declared, granted once and registered',
    withFeatures.failures.length === 0 &&
      withFeatures.features.length === clean.features.length + sampleManifests.length &&
      sampleManifests.length >= 3 &&
      sampleCommands.every((command) => withFeatures.commands.includes(command)),
    withFeatures.failures.join('; '),
  )
  const featuresExit = runOn(scratch)
  expect('the copy with the fixture features exits 0', featuresExit.status === 0, `exit ${featuresExit.status}`)

  for (const file of HANDLERS.values()) {
    write(file, read(file).replace(/\r?\n/g, '\r\n'))
  }
  const windowsCheckout = checkAt(scratch)
  expect('handler blocks with Windows line endings pass', windowsCheckout.failures.length === 0, windowsCheckout.failures.join('; '))

  const sampleCap = join(CAPS, 'feature-sample.json')
  const sampleManifest = join(FEATURES, 'sample.json')

  reset(true)
  write(sampleManifest, `\uFEFF${read(sampleManifest)}`)
  const withMark = checkAt(scratch)
  expect(
    'a manifest saved with a byte order mark still reads, as build.rs reads it',
    withMark.failures.length === 0 && withMark.commands.includes('sample_ping'),
    withMark.failures.join('; '),
  )
  const desktopRs = HANDLERS.get('desktop')
  const mobileRs = HANDLERS.get('mobile')

  red('a feature with no capability file turns it red', () => rmSync(join(scratch, sampleCap)), 'feature-sample.json: missing')
  red(
    "a feature command granted again by the console's file turns it red",
    () => edit(join(CAPS, console_capability), (cap) => cap.permissions.push('allow-sample-ping')),
    'granted 2 times',
  )
  red(
    'a feature capability scoped by window turns it red',
    () =>
      edit(sampleCap, (cap) => {
        delete cap.webviews
        cap.windows = ['main']
      }),
    'scoped by window',
  )
  red(
    'a phone feature capability scoped by window turns it red too',
    () =>
      edit(join(CAPS, 'feature-sample-phone.json'), (cap) => {
        delete cap.webviews
        cap.windows = ['main']
      }),
    'feature-sample-phone.json: scoped by window',
  )
  red(
    'a feature capability that also reaches the browser tabs turns it red',
    () => edit(sampleCap, (cap) => cap.webviews.push('tab-*')),
    'not ["main"]',
  )
  red(
    'a feature capability on a wildcard webview turns it red',
    () =>
      edit(sampleCap, (cap) => {
        cap.webviews = ['*']
      }),
    'not ["main"]',
  )
  red(
    "a feature capability on platforms its manifest does not name turns it red",
    () => edit(sampleCap, (cap) => cap.platforms.push('android')),
    'as the manifest\'s "desktop" says',
  )
  red(
    'a feature capability carrying another app command turns it red',
    () => edit(sampleCap, (cap) => cap.permissions.push('allow-daemon-info')),
    'not one of',
  )
  red(
    'a feature capability missing one of its commands turns it red',
    () =>
      edit(sampleCap, (cap) => {
        cap.permissions = cap.permissions.filter((permission) => permission !== 'allow-sample-echo')
      }),
    'no capability grants "allow-sample-echo"',
  )
  red(
    'a feature capability with the wrong identifier turns it red',
    () =>
      edit(sampleCap, (cap) => {
        cap.identifier = 'sample'
      }),
    'not "feature-sample"',
  )
  red(
    'a feature capability with no manifest turns it red',
    () => rmSync(join(scratch, sampleManifest)),
    'declares this feature',
  )
  red(
    'a manifest command the shell already declares turns it red',
    () => edit(sampleManifest, (manifest) => manifest.commands.push('daemon_info')),
    'is already in',
  )
  red(
    'a command two manifests declare turns it red',
    () => edit(join(FEATURES, 'sample-all.json'), (manifest) => manifest.commands.push('sample_ping')),
    'is already declared by',
  )
  red(
    'a manifest with an unknown platform turns it red',
    () =>
      edit(sampleManifest, (manifest) => {
        manifest.platform = 'web'
      }),
    'is not one of',
  )
  red(
    'a manifest with an unknown key turns it red',
    () => edit(sampleManifest, (manifest) => (manifest.command = ['x'])),
    'unknown key "command"',
  )
  red(
    'a manifest with no commands turns it red',
    () =>
      edit(sampleManifest, (manifest) => {
        manifest.commands = []
      }),
    'needs a "commands" list',
  )
  red(
    'a manifest command that is not snake case turns it red',
    () => edit(sampleManifest, (manifest) => manifest.commands.push('sampleOpen')),
    'is not a command name',
  )
  red(
    'a feature command missing from its handler block turns it red',
    () => write(desktopRs, read(desktopRs).replace('crate::features::sample::sample_echo,', '')),
    'does not register crate::features::sample::sample_echo',
  )
  red(
    "an all-platform command missing from the phone's handler block turns it red",
    () => write(mobileRs, read(mobileRs).replace('crate::features::sample_all::sample_all_ping,', '')),
    'does not register crate::features::sample_all::sample_all_ping',
  )
  red(
    "a desktop feature's command in the phone's handler block turns it red",
    () => write(mobileRs, appendToBlock(read(mobileRs), ['crate::features::sample::sample_ping,'])),
    'which no mobile or all manifest lists',
  )
  red(
    'a command registered twice turns it red',
    () => write(desktopRs, appendToBlock(read(desktopRs), ['crate::features::sample::sample_ping,'])),
    'twice',
  )
  red(
    'a shell command moved into the feature block turns it red',
    () => write(desktopRs, appendToBlock(read(desktopRs), ['crate::updates::update_check,'])),
    'only crate::features::<module>::<command> entries go there',
  )
  red(
    'a handler list without its feature block turns it red',
    () => write(desktopRs, read(desktopRs).replace(BLOCK_END, '')),
    'needs one',
  )

  reset(true)
  rmSync(join(scratch, sampleCap))
  const featureRedExit = runOn(scratch)
  expect('a copy with an ungranted feature exits non-zero', featureRedExit.status !== 0, `exit ${featureRedExit.status}`)

  rmSync(scratch, { recursive: true, force: true })

  for (const { what, ok, detail } of results) {
    if (ok) console.log(`  ok   ${what}`)
    else console.error(`  FAIL ${what}${detail ? `: ${detail}` : ''}`)
  }
  const failed = results.filter((result) => !result.ok).length
  if (failed > 0) {
    console.error(`self-test: ${failed} of ${results.length} expectation(s) failed`)
    process.exit(1)
  }
  console.log(`self-test ok: ${results.length} expectations, the checks fail when they should`)
}

// Lines appended to a handler list's feature commands block, the way a
// feature registers its commands.
function appendToBlock(source, lines) {
  const at = source.indexOf(BLOCK_END)
  if (at === -1) return source
  const indent = source.slice(source.lastIndexOf('\n', at) + 1, at)
  return source.slice(0, at) + lines.map((line) => `${line}\n${indent}`).join('') + source.slice(at)
}

if (process.argv.includes('--self-test')) {
  selfTest()
} else {
  const at = process.argv.indexOf('--root')
  const root = at === -1 ? repo : process.argv[at + 1]
  if (root === undefined) {
    console.error('tab acl: --root needs a directory')
    process.exit(1)
  }
  const { failures, names, commands, features } = checkAt(root)
  if (failures.length > 0) {
    console.error('tab acl: the capability scope has widened, or a command has no grant:')
    for (const failure of failures) console.error(`  ${failure}`)
    process.exit(1)
  }
  console.log(
    `tab acl ok: ${names.length} capability file(s), every non-phone one scoped to trusted console webviews, every declared command (${commands.length}) granted, ${features.length} shell feature(s) granted once and registered`,
  )
}
