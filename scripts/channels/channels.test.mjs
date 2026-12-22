import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

import { releaseProblems, requiredNames } from '../release-check.mjs'
import { caskFile } from './cask.mjs'
import { nixRelease } from './nix.mjs'
import { pkgbuildFile } from './pkgbuild.mjs'
import { parseSums, releaseFiles } from './release.mjs'
import { wingetFiles } from './winget.mjs'

const repo = 'morewebs/RMA'
const tag = 'v1.2.3'
const hash = (name) => createHash('sha256').update(name).digest('hex')
const names = ['RMA-Setup-x64.exe', 'RMA-Setup-x64.msi', 'RMA-universal.dmg', 'RMA-amd64.deb', 'RMA-x86_64.AppImage']
const sums = names.map((name, i) => `${hash(name)} ${i % 2 ? '*' : ' '}${name}`).join('\r\n')
const release = () => releaseFiles({ tag, repo, sums })
const url = (name) => `https://github.com/${repo}/releases/download/${tag}/${name}`

test('a checksum file is read in both its text and binary forms', () => {
  const map = parseSums(sums)
  assert.equal(map.size, names.length)
  for (const name of names) assert.equal(map.get(name), hash(name))
})

test('a release without a stable tag, or without the file asked for, is refused', () => {
  assert.throws(() => releaseFiles({ tag: 'v1.2.3-rc.1', repo, sums }), /stable version tag/)
  assert.throws(() => releaseFiles({ tag, repo, sums: '' }).hash('RMA-amd64.deb'), /RMA-amd64\.deb/)
})

test('winget lists the setup program per user and the MSI per machine', () => {
  const files = wingetFiles(release())
  assert.deepEqual(Object.keys(files).sort(), [
    'moreweb.RMA.installer.yaml', 'moreweb.RMA.locale.en-US.yaml', 'moreweb.RMA.yaml',
  ])
  for (const text of Object.values(files)) {
    assert.match(text, /^PackageIdentifier: moreweb\.RMA$/m)
    assert.match(text, /^PackageVersion: 1\.2\.3$/m)
  }
  const installer = files['moreweb.RMA.installer.yaml']
  const [, nsis, msi] = installer.split(/\n- /)
  assert.match(nsis, /InstallerType: nullsoft/)
  assert.match(nsis, /Scope: user/)
  assert.ok(nsis.includes(url('RMA-Setup-x64.exe')))
  assert.ok(nsis.includes(hash('RMA-Setup-x64.exe').toUpperCase()))
  assert.match(msi, /InstallerType: wix/)
  assert.match(msi, /Scope: machine/)
  assert.ok(msi.includes(url('RMA-Setup-x64.msi')))
  assert.ok(msi.includes(hash('RMA-Setup-x64.msi').toUpperCase()))
})

test('the cask leaves updating to the app and quits it on uninstall', () => {
  const cask = caskFile(release(), { minimumSystemVersion: '11.0' })
  assert.match(cask, /^cask "rma" do$/m)
  assert.match(cask, /version "1\.2\.3"/)
  assert.ok(cask.includes(`sha256 "${hash('RMA-universal.dmg')}"`))
  assert.ok(cask.includes(`url "https://github.com/${repo}/releases/download/v#{version}/RMA-universal.dmg"`))
  assert.match(cask, /auto_updates true/)
  assert.match(cask, /depends_on macos: :big_sur/)
  assert.match(cask, /strategy :github_releases/)
  assert.match(cask, /uninstall quit: "space\.moreweb\.openremote"/)
  assert.match(cask, /zap trash: \[/)
  assert.throws(() => caskFile(release(), { minimumSystemVersion: '9.0' }), /9\.0/)
})

test('the Arch package comes from the .deb and offers both secret stores', () => {
  const pkgbuild = pkgbuildFile(release())
  assert.match(pkgbuild, /^pkgname=rma-bin$/m)
  assert.match(pkgbuild, /^pkgver=1\.2\.3$/m)
  assert.ok(pkgbuild.includes(url('RMA-amd64.deb')))
  assert.ok(pkgbuild.includes(`sha256sums=('${hash('RMA-amd64.deb')}')`))
  assert.match(pkgbuild, /'gnome-keyring:/)
  assert.match(pkgbuild, /'kwallet:/)
})

test('the flake is pinned to the AppImage of one release', () => {
  assert.deepEqual(nixRelease(release()), { version: '1.2.3', sha256: hash('RMA-x86_64.AppImage') })
  const root = new URL('../../', import.meta.url)
  const pinned = JSON.parse(readFileSync(new URL('nix/release.json', root), 'utf8'))
  assert.match(pinned.version, /^\d+\.\d+\.\d+$/)
  assert.match(pinned.sha256, /^[0-9a-f]{64}$/)
  const flake = readFileSync(new URL('flake.nix', root), 'utf8')
  for (const part of ['nix/release.json', 'appimageTools.wrapType2', 'nixosModules.default', 'overlays.default', 'desktopShortcut', 'graphical-session.target']) {
    assert.ok(flake.includes(part), part)
  }
})

test('every release needs its checksums and the rpm', () => {
  const all = requiredNames(tag)
  for (const name of ['SHA256SUMS', 'OpenRemote-x86_64.rpm', 'RMA-x86_64.rpm']) {
    const problems = releaseProblems({ tag: 'v1.2.3-rc.1', repo, names: all.filter((n) => n !== name), manifest: null })
    assert.ok(problems.some((p) => p.includes(name)), `${name}: ${problems.join('; ')}`)
  }
})

test('the release workflow builds and stages the rpm', () => {
  const workflow = readFileSync(new URL('../../.github/workflows/release.yml', import.meta.url), 'utf8')
  assert.ok(workflow.includes('--bundles appimage,deb,rpm'))
  assert.ok(!/--bundles appimage,deb(?!,rpm)/.test(workflow))
  assert.ok(workflow.includes('OpenRemote-x86_64.rpm'))
})

test('each generator writes its files from a checksum file on the command line', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'channels-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const file = join(dir, 'SHA256SUMS')
  writeFileSync(file, sums)
  const wanted = {
    'winget.mjs': 'winget/moreweb.RMA.installer.yaml',
    'cask.mjs': 'Casks/rma.rb',
    'pkgbuild.mjs': 'rma-bin/PKGBUILD',
    'nix.mjs': 'release.json',
  }
  for (const [script, output] of Object.entries(wanted)) {
    const path = fileURLToPath(new URL(`./${script}`, import.meta.url))
    const run = spawnSync(process.execPath, [path, tag, repo, file, join(dir, 'out')], { encoding: 'utf8' })
    assert.equal(run.status, 0, run.stderr)
    assert.ok(readFileSync(join(dir, 'out', output), 'utf8').includes('1.2.3'), script)
  }
})
