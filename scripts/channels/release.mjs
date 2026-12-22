// What the channel generators share: one stable release as its SHA256SUMS
// describes it, and the command line each of them answers to.
//
//   node scripts/channels/<name>.mjs <tag> <owner/repo> <SHA256SUMS> [<out-dir>]
//
// SHA256SUMS is the release's own file (scripts/publish-stable.sh writes it).
// Output goes to dist/channels/ unless another folder is named. Nothing here
// reaches the network or publishes anything.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

export function parseSums(text) {
  const sums = new Map()
  for (const line of String(text).split(/\r?\n/)) {
    const match = /^([0-9a-fA-F]{64}) [ *](.+)$/.exec(line.trim())
    if (match) sums.set(match[2], match[1].toLowerCase())
  }
  return sums
}

export function releaseFiles({ tag, repo, sums }) {
  const version = /^v(\d+\.\d+\.\d+)$/.exec(tag ?? '')?.[1]
  if (!version) throw new Error(`not a stable version tag: ${tag}`)
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo ?? '')) throw new Error(`not an owner/repo: ${repo}`)
  const known = parseSums(sums)
  return {
    tag,
    version,
    repo,
    url: (name) => `https://github.com/${repo}/releases/download/${tag}/${name}`,
    hash: (name) => {
      const hash = known.get(name)
      if (!hash) throw new Error(`SHA256SUMS does not list ${name}`)
      return hash
    },
  }
}

/// Runs `files(release)` ({ relative path: text }) when `moduleUrl` is the
/// script node was started with.
export function runGenerator(moduleUrl, files) {
  if (!process.argv[1] || fileURLToPath(moduleUrl) !== process.argv[1]) return
  const [tag, repo, sumsFile, outDir = 'dist/channels'] = process.argv.slice(2)
  if (!tag || !repo || !sumsFile) {
    console.error('usage: <tag> <owner/repo> <SHA256SUMS> [<out-dir>]')
    process.exit(2)
  }
  const release = releaseFiles({ tag, repo, sums: readFileSync(sumsFile, 'utf8') })
  for (const [name, text] of Object.entries(files(release))) {
    const path = join(outDir, name)
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, text)
    console.log(`wrote ${path}`)
  }
}
