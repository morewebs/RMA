// Says whether a release carries everything a visitor and an installed app
// reach for: each platform's version-free installers under both the
// OpenRemote- and the RMA- name, each desktop update file with its signature,
// the program a server runs with its signature and the checksums its installer reads,
// and, for a stable vX.Y.Z tag, a latest.json with an entry for every update
// platform that points at this release's own files.
//
// The publish script runs it three times: on the files this run built, before
// anything is created; on the draft, before it is published; and on whatever
// `releases/latest` serves once it is. A published release here is immutable,
// so the first two are the only points at which a gap can still be fixed.
//
// Usage:
//   node scripts/release-check.mjs [--without-mac] <tag> <owner/repo> <names-file> [<latest.json>]
//
// <names-file> lists the release's asset names, one per line. Exits 1 and
// prints one line per gap when anything is missing. --without-mac is for a
// release made while GitHub had no Mac: it must then carry no Mac update at
// all, so that installed Mac apps are offered nothing rather than an old build.
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { UPDATE_ASSETS } from './updater-manifest.mjs'

// The version-free names each platform job stages (release.yml), the update
// file whose signature the feed carries for that platform, and what a machine
// without the app installs and updates from (install/, and the daemon itself).
export const PLATFORMS = {
  Windows: { installers: ['OpenRemote-Setup-x64.exe', 'OpenRemote-Setup-x64.msi'], update: 'OpenRemote-Setup-x64.exe',
    daemons: ['openremote-daemon-windows-x64.exe'], sums: 'SHA256SUMS-cli-windows-x64' },
  Linux: { installers: ['OpenRemote-x86_64.AppImage', 'OpenRemote-amd64.deb'], update: 'OpenRemote-x86_64.AppImage',
    daemons: ['openremote-daemon-linux-x86_64', 'openremote-daemon-linux-aarch64'], sums: 'SHA256SUMS' },
  macOS: { installers: ['OpenRemote-universal.dmg'], update: 'OpenRemote-universal.app.tar.gz',
    daemons: ['openremote-daemon-macos-universal'], sums: 'SHA256SUMS-cli-macos-universal' },
  Android: { installers: ['OpenRemote-universal.apk', 'OpenRemote-arm64.apk', 'OpenRemote-armv7.apk'] },
}

const STABLE = /^v(\d+\.\d+\.\d+)$/

export const brandedName = (name) => name.replace(/^OpenRemote-/, 'RMA-')

function platformNames({ installers, update, daemons = [], sums }) {
  const names = installers.flatMap((name) => [name, brandedName(name)])
  if (update) names.push(update, `${update}.sig`)
  for (const daemon of daemons) names.push(daemon, `${daemon}.sig`)
  if (sums) names.push(sums)
  return [...new Set(names)]
}

/// Every asset name a complete release for `tag` carries.
export function requiredNames(tag) {
  const names = Object.values(PLATFORMS).flatMap(platformNames)
  if (STABLE.test(tag)) names.push('latest.json')
  return names
}

/// One line per gap, each led by the platform it costs; empty when complete.
/// `names` are the release's asset names, `manifest` its parsed latest.json
/// (or null when it has none).
export function releaseProblems({ tag, repo, names, manifest, withoutMac = false }) {
  const have = new Set(names)
  const problems = []
  const platforms = Object.entries(PLATFORMS).filter(([platform]) => !(withoutMac && platform === 'macOS'))
  if (withoutMac) {
    const { update } = PLATFORMS.macOS
    for (const name of [update, `${update}.sig`]) {
      if (have.has(name)) problems.push(`macOS: ${name} is here, in a release made without a Mac`)
    }
    for (const key of UPDATE_ASSETS[update]) {
      if (manifest?.platforms?.[key]) problems.push(`macOS: latest.json has a ${key} entry, in a release made without a Mac`)
    }
  }
  for (const [platform, entry] of platforms) {
    for (const name of platformNames(entry)) {
      if (!have.has(name)) problems.push(`${platform}: ${name} is missing`)
    }
  }
  const version = STABLE.exec(tag)?.[1]
  if (!version) return problems

  if (!have.has('latest.json') || !manifest) {
    problems.push('every desktop platform: latest.json is missing, so installed apps are offered no update')
    return problems
  }
  if (manifest.version !== version) {
    problems.push(`every desktop platform: latest.json is for ${manifest.version}, not ${version}`)
  }
  for (const [platform, { update }] of platforms) {
    if (!update) continue
    const url = `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(update)}`
    for (const key of UPDATE_ASSETS[update]) {
      const entry = manifest.platforms?.[key]
      if (!entry) {
        problems.push(`${platform}: latest.json has no ${key} entry`)
      } else if (entry.url !== url) {
        problems.push(`${platform}: latest.json sends ${key} to ${entry.url}, not ${url}`)
      } else if (!String(entry.signature ?? '').trim()) {
        problems.push(`${platform}: latest.json has no signature for ${key}`)
      }
    }
  }
  return problems
}

function main(argv) {
  const withoutMac = argv.includes('--without-mac')
  const [tag, repo, namesFile, manifestFile] = argv.filter((arg) => arg !== '--without-mac')
  if (!tag || !repo || !namesFile) {
    console.error('usage: node scripts/release-check.mjs [--without-mac] <tag> <owner/repo> <names-file> [<latest.json>]')
    process.exit(2)
  }
  const names = readFileSync(namesFile, 'utf8').split(/\r?\n/).map((n) => n.trim()).filter(Boolean)
  const manifest = manifestFile ? JSON.parse(readFileSync(manifestFile, 'utf8')) : null
  const problems = releaseProblems({ tag, repo, names, manifest, withoutMac })
  if (problems.length > 0) {
    for (const problem of problems) console.error(`release-check: ${tag}: ${problem}`)
    process.exit(1)
  }
  console.log(`release-check: ${tag} carries every platform${withoutMac ? ' but the Mac' : ''} (${names.length} files)`)
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main(process.argv.slice(2))
