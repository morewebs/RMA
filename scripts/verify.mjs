// Local pre-push verification runner mirroring the console CI contract.
// Usage: node scripts/verify.mjs [--with-rust]
import { spawnSync } from 'node:child_process'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const withRust = process.argv.includes('--with-rust')

function runNpmStep(args, cwd) {
  if (process.platform === 'win32') {
    const cli = process.env.npm_execpath
      ?? join(dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js')
    return spawnSync(process.execPath, [cli, ...args], { cwd, stdio: 'inherit' })
  }
  return spawnSync('npm', args, { cwd, stdio: 'inherit' })
}

const steps = [
  { label: 'console + npm + script + sdk tests', npm: ['test'], cwd: root },
  { label: 'biome lint', npm: ['run', 'lint'], cwd: root },
  { label: 'translation catalogs', cmd: process.execPath, args: ['scripts/i18n.mjs', 'check'], cwd: root },
  { label: 'capability ACL guard', cmd: process.execPath, args: ['scripts/check-tab-acl.mjs'], cwd: root },
  { label: 'capability ACL self-test', cmd: process.execPath, args: ['scripts/check-tab-acl.mjs', '--self-test'], cwd: root },
  { label: 'desktop console build', npm: ['run', 'build'], cwd: root },
  { label: 'web console build', npm: ['run', 'build:web'], cwd: root },
]

if (withRust) {
  steps.push(
    { label: 'daemon rustfmt', cmd: 'cargo', args: ['fmt', '--all', '--check'], cwd: `${root}daemon` },
    { label: 'daemon clippy', cmd: 'cargo', args: ['clippy', '--all-targets', '--locked', '--', '-D', 'warnings'], cwd: `${root}daemon` },
    { label: 'daemon prompt budget', cmd: 'cargo', args: ['test', '--locked', '-p', 'openremote-daemon', '--lib', 'what_a_chat_pays', '--', '--nocapture'], cwd: `${root}daemon` },
    { label: 'daemon test suite', cmd: 'cargo', args: ['test', '--locked'], cwd: `${root}daemon` },
    { label: 'shell rustfmt', cmd: 'cargo', args: ['fmt', '--all', '--check'], cwd: `${root}src-tauri` },
    { label: 'shell clippy', cmd: 'cargo', args: ['clippy', '--all-targets', '--locked', '--', '-D', 'warnings'], cwd: `${root}src-tauri` },
    { label: 'shell tests', cmd: 'cargo', args: ['test', '--locked'], cwd: `${root}src-tauri` },
  )
}

for (const step of steps) {
  console.log(`\n==> ${step.label}`)
  const res = step.npm
    ? runNpmStep(step.npm, step.cwd)
    : spawnSync(step.cmd, step.args, { cwd: step.cwd, stdio: 'inherit' })
  if (res.error) throw res.error
  if (res.status !== 0) {
    console.error(`\nFAILED: ${step.label} (exit ${res.status})`)
    process.exit(res.status ?? 1)
  }
}

console.log('\nALL VERIFY GATES PASSED')
