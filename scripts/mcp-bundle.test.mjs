import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { crc32, inflateRawSync } from 'node:zlib'
import { BUNDLE, pack, registryEntry } from './mcp-bundle.mjs'

// Reads a zip through its central directory, as an unpacker does.
function unzip(bytes) {
  const end = bytes.length - 22
  assert.equal(bytes.toString('latin1', end, end + 4), 'PK\x05\x06')
  const files = {}
  let at = bytes.readUInt32LE(end + 16)
  for (let n = bytes.readUInt16LE(end + 10); n > 0; n--) {
    assert.equal(bytes.toString('latin1', at, at + 4), 'PK\x01\x02')
    const nameLength = bytes.readUInt16LE(at + 28)
    const name = bytes.toString('utf8', at + 46, at + 46 + nameLength)
    const local = bytes.readUInt32LE(at + 42)
    assert.equal(bytes.toString('latin1', local, local + 4), 'PK\x03\x04')
    const start = local + 30 + bytes.readUInt16LE(local + 26)
    const data = inflateRawSync(bytes.subarray(start, start + bytes.readUInt32LE(at + 20)))
    assert.equal(data.length, bytes.readUInt32LE(at + 24), name)
    assert.equal(crc32(data), bytes.readUInt32LE(at + 16), name)
    files[name] = { data, mode: (bytes.readUInt32LE(at + 38) >>> 16) & 0o777 }
    at += 46 + nameLength
  }
  assert.equal(at, end)
  return files
}

function assets(t, names) {
  const dir = mkdtempSync(join(tmpdir(), 'mcp-bundle-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  for (const name of names) writeFileSync(join(dir, name), `binary ${name}`)
  return dir
}

const all = ['rma-mcp-linux-x86_64', 'rma-mcp-macos-universal', 'rma-mcp-windows-x64.exe']

test('the bundle holds an executable server for every platform its manifest names', (t) => {
  const files = unzip(readFileSync(pack('v0.6.24', assets(t, all))))
  const manifest = JSON.parse(files['manifest.json'].data)
  assert.equal(manifest.version, '0.6.24')
  const { command, platform_overrides: overrides } = manifest.server.mcp_config
  for (const [path, from] of [[command, all[0]], [overrides.darwin.command, all[1]], [overrides.win32.command, all[2]]]) {
    const file = files[path.replace('${__dirname}/', '')]
    assert.equal(file.data.toString(), `binary ${from}`)
    assert.equal(file.mode, 0o755)
  }
  assert.ok(files[manifest.icon].data.length > 0)
})

test('a missing platform stops the bundle', (t) => {
  assert.throws(() => pack('v0.6.24', assets(t, all.slice(1))), /rma-mcp-linux-x86_64/)
})

test('the registry entry points at the release file and carries its hash', () => {
  const entry = registryEntry('v0.6.24', 'morewebs/RMA', Buffer.from('bundle'))
  assert.equal(entry.name, 'io.github.morewebs/rma')
  assert.equal(entry.version, '0.6.24')
  assert.ok(entry.description.length <= 100)
  assert.deepEqual(entry.packages, [{
    registryType: 'mcpb',
    identifier: `https://github.com/morewebs/RMA/releases/download/v0.6.24/${BUNDLE}`,
    fileSha256: createHash('sha256').update('bundle').digest('hex'),
    transport: { type: 'stdio' },
  }])
})

test('the release packs the bundle before it is published and then lists it', () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\r\n/g, '\n')
  const publish = read('./publish-stable.sh')
  assert.ok(publish.indexOf('mcp-bundle.mjs pack') > publish.indexOf('mac"/* assets/'))
  assert.ok(publish.indexOf('mcp-bundle.mjs pack') < publish.indexOf('retry create_draft'))
  assert.match(publish, /-name 'rma-mcp\.mcpb'/)
  const release = read('../.github/workflows/release.yml')
  assert.match(release, /\n {2}mcp-registry:\n {4}needs: publish\n/)
})
