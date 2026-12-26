// Packs the three rma-mcp binaries of a release into one MCP bundle
// (rma-mcp.mcpb, a zip with a manifest.json), and writes the MCP Registry entry
// that points at it.
//
// Usage:
//   node scripts/mcp-bundle.mjs pack <vX.Y.Z> <assets-dir>
//   node scripts/mcp-bundle.mjs entry <vX.Y.Z> <owner/repo> <bundle-file> <out.json>
//
// `pack` runs before the release is published, because a published release
// takes no new file. `entry` fills server.json with the version, the download
// address and the hash of the bundle as people download it.
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { crc32, deflateRawSync } from 'node:zlib'

export const BUNDLE = 'rma-mcp.mcpb'
const root = fileURLToPath(new URL('..', import.meta.url))
const BINARIES = [
  ['rma-mcp-linux-x86_64', 'server/rma-mcp-linux'],
  ['rma-mcp-macos-universal', 'server/rma-mcp-macos'],
  ['rma-mcp-windows-x64.exe', 'server/rma-mcp.exe'],
]

const versionOf = (tag) => {
  const version = /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)$/.exec(tag)?.[1]
  if (!version) throw new Error(`mcp-bundle: ${tag} is not a version tag`)
  return version
}

export function bundleManifest(tag) {
  return {
    manifest_version: '0.3',
    name: 'rma',
    display_name: 'RMA',
    version: versionOf(tag),
    description: 'Start, steer and approve coding agent chats running in RMA on this computer.',
    long_description: 'Connects an MCP client to RMA on the same computer, to list and read chats, start and prompt them, and answer approvals. RMA has to be installed: https://rma.sh. The Linux binary is for x86_64.',
    author: { name: 'moreweb', url: 'https://moreweb.space' },
    repository: { type: 'git', url: 'https://github.com/morewebs/RMA.git' },
    homepage: 'https://rma.sh',
    support: 'https://github.com/morewebs/RMA/issues',
    icon: 'icon.png',
    license: 'MPL-2.0',
    keywords: ['claude-code', 'codex', 'coding-agents', 'remote-control'],
    tools_generated: true,
    server: {
      type: 'binary',
      entry_point: 'server/rma-mcp-linux',
      mcp_config: {
        command: '${__dirname}/server/rma-mcp-linux',
        args: [],
        platform_overrides: {
          darwin: { command: '${__dirname}/server/rma-mcp-macos' },
          win32: { command: '${__dirname}/server/rma-mcp.exe' },
        },
      },
    },
    compatibility: { platforms: ['darwin', 'win32', 'linux'] },
  }
}

/// A zip of `entries` ({ name, data, mode }). Unix modes are kept, so that the
/// binaries stay executable, and the dates are fixed, so that the same input
/// gives the same bytes.
export function zip(entries) {
  const parts = []
  const directory = []
  let offset = 0
  for (const { name, data, mode } of entries) {
    const path = Buffer.from(name)
    const packed = deflateRawSync(data, { level: 9 })
    const shared = Buffer.alloc(26)
    shared.writeUInt16LE(20, 0) // needs zip 2.0
    shared.writeUInt16LE(0x0800, 2) // UTF-8 names
    shared.writeUInt16LE(8, 4) // deflate
    shared.writeUInt16LE(0x21, 8) // 1980-01-01
    shared.writeUInt32LE(crc32(data), 10)
    shared.writeUInt32LE(packed.length, 14)
    shared.writeUInt32LE(data.length, 18)
    shared.writeUInt16LE(path.length, 22)
    parts.push(Buffer.from('PK\x03\x04', 'latin1'), shared, path, packed)
    const tail = Buffer.alloc(14)
    tail.writeUInt32LE(((0o100000 | mode) << 16) >>> 0, 6)
    tail.writeUInt32LE(offset, 10)
    // Version made by: 3 is Unix, which is what makes the mode count.
    directory.push(Buffer.from('PK\x01\x02\x14\x03', 'latin1'), shared, tail, path)
    offset += 4 + shared.length + path.length + packed.length
  }
  const central = Buffer.concat(directory)
  const end = Buffer.alloc(22)
  end.write('PK\x05\x06', 0, 'latin1')
  end.writeUInt16LE(entries.length, 8)
  end.writeUInt16LE(entries.length, 10)
  end.writeUInt32LE(central.length, 12)
  end.writeUInt32LE(offset, 16)
  return Buffer.concat([...parts, central, end])
}

export function pack(tag, dir) {
  const file = join(dir, BUNDLE)
  writeFileSync(file, zip([
    { name: 'manifest.json', data: Buffer.from(`${JSON.stringify(bundleManifest(tag), null, 2)}\n`), mode: 0o644 },
    { name: 'icon.png', data: readFileSync(join(root, 'src-tauri/icons/128x128@2x.png')), mode: 0o644 },
    { name: 'LICENSE', data: readFileSync(join(root, 'LICENSE')), mode: 0o644 },
    ...BINARIES.map(([from, name]) => ({ name, data: readFileSync(join(dir, from)), mode: 0o755 })),
  ]))
  return file
}

export function registryEntry(tag, repo, bundle) {
  const entry = JSON.parse(readFileSync(join(root, 'server.json'), 'utf8'))
  entry.version = versionOf(tag)
  entry.packages = [{
    registryType: 'mcpb',
    identifier: `https://github.com/${repo}/releases/download/${tag}/${BUNDLE}`,
    fileSha256: createHash('sha256').update(bundle).digest('hex'),
    transport: { type: 'stdio' },
  }]
  return entry
}

function main([command, tag, ...rest]) {
  if (command === 'pack' && rest.length === 1) {
    console.log(`mcp-bundle: wrote ${pack(tag, rest[0])}`)
  } else if (command === 'entry' && rest.length === 3) {
    const [repo, bundle, out] = rest
    writeFileSync(out, `${JSON.stringify(registryEntry(tag, repo, readFileSync(bundle)), null, 2)}\n`)
  } else {
    console.error('usage: node scripts/mcp-bundle.mjs pack <tag> <assets-dir> | entry <tag> <owner/repo> <bundle-file> <out.json>')
    process.exit(2)
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main(process.argv.slice(2))
