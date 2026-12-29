// The `machines` scenario: an account whose machines are in every state the
// Machines page has words for, and hosts to install on that each end another way.
import { randomUUID } from 'node:crypto'

const GB = 1024 ** 3
const NEW = '0.6.29'
const OLD = '0.6.28'

const status = (more = {}) => ({
  system: 'linux', system_name: 'Ubuntu 24.04', arch: 'x86_64', release: NEW, latest: NEW, updates: 'here',
  update: null, keeps: 'always', risks: [], disk: { free: 61 * GB, total: 80 * GB }, pressure: null, started_at_ms: Date.now() - 86_400_000, ...more,
})

function sample(now) {
  const ago = (minutes) => Math.floor(now / 1000) - minutes * 60
  const machine = (id, name, platform, more = {}) => ({
    id, name, kind: 'machine', platform, app_version: OLD, online: true, last_seen_at: ago(0), created_via: 'enrollment', ...more,
  })
  return {
    devices: [
      { id: 'preview-desktop', name: 'Preview desktop', kind: 'desktop', platform: 'windows', app_version: NEW, online: true },
      machine('hetzner-1', 'hetzner-1', 'linux'),
      machine('gpu-box', 'gpu-box', 'linux'),
      machine('mac-mini', 'mac-mini', 'macos', { online: false, last_seen_at: ago(95) }),
      machine('studio', 'studio-mac', 'macos'),
      machine('win-build', 'WIN-BUILD-01', 'windows'),
      machine('old-vps', 'old-vps', 'linux', { app_version: '0.4.0' }),
      machine('rebuilt', 'rebuilt-server', 'linux', { problem: 'key_changed' }),
      machine('long', 'ip-10-24-118-203.eu-central-1.compute.internal.example-company.net', 'linux', { online: false, last_seen_at: ago(60 * 24 * 40) }),
      { id: 'laptop', name: 'Travel laptop', kind: 'desktop', platform: 'macos', app_version: OLD, online: false, last_seen_at: ago(60 * 30), created_via: 'login' },
      { id: 'browser', name: 'Firefox on Windows', kind: 'web', platform: 'web', app_version: 'web', online: false, last_seen_at: ago(12), created_via: 'login' },
    ],
    statuses: {
      'preview-desktop': status({ system: 'windows', system_name: 'Windows 11', updates: 'app', keeps: 'app', disk: { free: 214 * GB, total: 930 * GB } }),
      'hetzner-1': status({ release: OLD, terminals: 2 }),
      'gpu-box': status({ release: OLD, terminals: 1, disk: { free: 3 * GB, total: 480 * GB } }),
      studio: status({ system: 'macos', system_name: 'macOS 26.1', arch: 'arm64', keeps: 'login', risks: ['sleep', 'login', 'filevault'] }),
      'win-build': status({ system: 'windows', system_name: 'Windows Server 2025', release: OLD, update: { state: 'failed', version: NEW, back_on: OLD } }),
    },
  }
}

/** The projects each machine holds. Two hold one of the same name. */
export const MACHINE_PROJECTS = {
  'hetzner-1': [{ id: 'h-shop', folders: ['/srv/shop-api'] }, { id: 'h-site', folders: ['/srv/website'] }],
  'gpu-box': [{ id: 'g-rank', folders: ['/data/ranking'] }],
  studio: [{ id: 's-icons', folders: ['/Users/sam/Icons'] }],
}

const open = (port, program, folder = null) => ({ port, program, folder })
const PORTS = {
  'preview-desktop': [open(5190, 'node', 'C:\\Users\\alex\\RMA')],
  'hetzner-1': [open(22, null), open(3000, 'node', '/srv/shop-api'), open(4321, 'node', '/srv/website'), open(5432, 'postgres'), open(6379, null)],
  'gpu-box': [open(8888, 'jupyter-lab', '/data/ranking')],
  studio: [open(5000, 'ControlCenter'), open(7000, 'ControlCenter')],
}

const HOSTS = [
  ['hetzner-2', 'deploy@49.12.8.77'], ['build-arm', 'ubuntu@10.0.4.12:2222'], ['nas', 'admin@192.168.1.20'], ['staging', 'staging'],
  ['prod-eu', 'deploy@prod-eu.example.test'], ['prod-us', 'deploy@prod-us.example.test'], ['pi', 'pi@raspberrypi.local'], ['bastion', 'ops@bastion.example.test'], ['old-router', 'root@192.168.1.1'],
].map(([name, address]) => ({ name, address }))
// How each host ends, by its place in the list that was chosen.
const ENDS = { nas: 'password', 'prod-us': 'refused', 'old-router': 'unsupported', bastion: 'unreachable' }
const ASKS = new Set(['build-arm'])

export function createMockMachines({ step = 1400 } = {}) {
  let world = sample(Date.now())
  let runs = []
  const timers = new Set()
  const later = (ms, work) => {
    const timer = setTimeout(() => { timers.delete(timer); work() }, ms)
    timers.add(timer)
  }

  function walk(run) {
    run.state = 'connecting'
    delete run.problem
    later(step, () => {
      if (ASKS.has(run.host) && !run.trusted) {
        Object.assign(run, { state: 'confirm_host', key_type: 'ed25519', fingerprint: 'SHA256:9x0Qm3mWcV1m0m7oJ2kZb8yqkUu5l1sYw4t6Jr2hK5E' })
        return
      }
      if (ENDS[run.host]) { Object.assign(run, { state: 'failed', problem: ENDS[run.host] }); return }
      run.state = 'installing'
      later(step * 2, () => {
        run.state = 'joining'
        later(step, () => {
          const id = `setup-${run.host}`
          world.devices.push({ id, name: run.host, kind: 'machine', platform: 'linux', app_version: NEW, online: true, created_via: 'enrollment' })
          world.statuses[id] = status()
          Object.assign(run, { device_id: id, state: run.apps.length ? 'apps' : 'ready', app: 'Claude Code' })
          if (run.apps.length) later(step * 2, () => { run.state = 'ready' })
        })
      })
    })
  }

  function update(id, version) {
    const at = world.statuses[id]
    const device = world.devices.find((row) => row.id === id)
    at.update = { state: 'downloading', version }
    later(step * 2, () => {
      at.update = { state: 'restarting', version }
      device.online = false
      later(step * 2, () => {
        Object.assign(at, { release: version, update: null, started_at_ms: Date.now() })
        Object.assign(device, { online: true, app_version: version })
      })
    })
  }

  return {
    reset({ crowd = 0, alone = false } = {}) {
      for (const timer of timers) clearTimeout(timer)
      timers.clear()
      runs = []
      world = sample(Date.now())
      if (alone) world.devices.splice(1)
      for (let i = 1; i <= crowd; i += 1) {
        world.devices.push({ id: `crowd-${i}`, name: `worker-${String(i).padStart(2, '0')}`, kind: 'machine', platform: 'linux', app_version: OLD, online: i % 7 !== 0, last_seen_at: Math.floor(Date.now() / 1000) - i * 3600, created_via: 'enrollment' })
        world.statuses[`crowd-${i}`] = status({ release: i % 5 ? NEW : OLD })
      }
    },
    devices: () => world.devices,
    /** What this scenario answers for a request, or null to leave it to the rest. */
    answer({ method, path, device, body }) {
      const id = device ?? 'preview-desktop'
      if (path === '/machine/ports') return id === 'old-vps' ? { missing: true, status: 403 } : { ports: PORTS[id] ?? [] }
      if (path === '/sites' && method === 'POST') {
        const there = world.devices.find((row) => row.id === body.machine)
        if (!there?.online) return { missing: true, status: 503, code: 'offline' }
        if (!PORTS[body.machine]?.some((each) => each.port === body.port)) return { missing: true, status: 502, code: 'silent' }
        // Port 3000 is in use on the preview's computer.
        return { id: `${body.machine}-${body.port}`, machine: body.machine, port: body.port, at: body.at ?? (body.port === 3000 ? 13000 : body.port) }
      }
      if (path.startsWith('/sites/') && method === 'DELETE') return { ok: true }
      if (path === '/cloud/enrollments' && method === 'POST') {
        const code = `mwe_${randomUUID().replaceAll('-', '')}`
        return { id: randomUUID(), code, expires_at: Math.floor(Date.now() / 1000) + 3600, install_command: `curl -fsSL https://rma.sh/install.sh | sh -s -- ${code}` }
      }
      if (path === '/__preview/enrolled' && method === 'POST') {
        const joined = { id: randomUUID(), name: body.name ?? 'home-server', kind: 'machine', platform: body.platform ?? 'linux', app_version: NEW, online: false, created_via: 'enrollment' }
        world.devices.push(joined)
        world.statuses[joined.id] = status()
        later(step * 2, () => { joined.online = true })
        return { ok: true }
      }
      const kind = path.match(/^\/cloud\/devices\/([^/]+?)(?:\/kind)?$/)
      if (kind) {
        if (method === 'DELETE') world.devices = world.devices.filter((row) => row.id !== kind[1])
        else Object.assign(world.devices.find((row) => row.id === kind[1]) ?? {}, body.kind ? { kind: body.kind } : {})
        return { ok: true }
      }
      if (path === '/machine-setup/hosts') return { hosts: HOSTS }
      if (path === '/machine-setup' && method === 'GET') return { runs }
      if (path === '/machine-setup/runs') {
        runs = runs.filter((row) => row.state !== 'ready')
        for (const host of body.hosts) {
          const run = { id: randomUUID(), host, apps: body.apps ?? [] }
          runs = [...runs.filter((row) => row.host !== host), run]
          walk(run)
        }
        return { ok: true }
      }
      const act = path.match(/^\/machine-setup\/runs\/([^/]+)\/(trust|retry|cancel|joined)$/)
      if (act) {
        const run = runs.find((row) => row.id === act[1])
        if (act[2] === 'cancel') runs = runs.filter((row) => row !== run)
        else if (act[2] === 'joined') Object.assign(run, { state: 'ready', device_id: body.device_id })
        else { run.trusted ||= act[2] === 'trust'; walk(run) }
        return { ok: true }
      }
      if (!path.startsWith('/machine/')) return null
      const at = world.statuses[id]
      if (!at) return { missing: true }
      if (at.away) return { missing: true, status: 502 }
      if (path === '/machine/status') return { ...at, name: world.devices.find((row) => row.id === id)?.name }
      if (path === '/machine/update') {
        if (method === 'DELETE') at.update = null
        else if (body.when === 'idle') at.update = { state: 'waiting', version: body.version }
        else update(id, body.version)
        return { ok: true }
      }
      if (path === '/machine/restart') {
        const row = world.devices.find((one) => one.id === id)
        row.online = false
        at.away = true
        later(step * 2, () => { row.online = true; at.away = false; at.started_at_ms = Date.now() })
        return { ok: true }
      }
      if (path === '/machine/name') world.devices.find((row) => row.id === id).name = body.name
      if (path === '/machine/log') return { text: Array.from({ length: 40 }, (_, i) => `2026-12-29T14:${String(i).padStart(2, '0')}:07Z  INFO relay connected, 2 chats running`).join('\n') }
      return { ok: true }
    },
    close() { for (const timer of timers) clearTimeout(timer) },
  }
}
