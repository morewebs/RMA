// The terminals of the preview's machines: a small pretend shell, with enough
// in it to type, scroll, fill the screen, wait, fail and end.

import { randomUUID } from 'node:crypto'

const KEPT = 512 * 1024
const PART = 256 * 1024
const HERE = { user: 'alex', host: 'desk', home: 'C:\\Users\\alex', shells: [{ id: 'pwsh', name: 'PowerShell 7' }, { id: 'powershell', name: 'Windows PowerShell' }, { id: 'cmd', name: 'Command Prompt' }] }
const MACHINES = {
  'hetzner-1': { user: 'dev', host: 'hetzner-1', home: '/home/dev', shells: [{ id: '/bin/bash', name: 'bash' }, { id: '/usr/bin/zsh', name: 'zsh' }] },
  'gpu-box': { user: 'dev', host: 'gpu-box', home: '/home/dev', shells: [{ id: '/bin/bash', name: 'bash' }] },
  studio: { user: 'sam', host: 'studio', home: '/Users/sam', shells: [{ id: '/bin/zsh', name: 'zsh' }, { id: '/bin/bash', name: 'bash' }] },
  'win-build': { user: 'build', host: 'win-build', home: 'C:\\Users\\build', shells: [{ id: 'powershell', name: 'Windows PowerShell' }] },
}
const FILES = ['README.md', 'package.json', 'src', 'test']
const sleep = (ms) => new Promise((resolve) => { setTimeout(resolve, ms) })

class Shell {
  constructor(machine, { folder, shell, cols, rows }) {
    this.on = MACHINES[machine] ?? HERE
    this.id = randomUUID()
    this.shell = (this.on.shells.find((each) => each.id === shell) ?? this.on.shells[0]).name
    this.folder = folder ?? this.on.home
    this.at = this.folder
    this.size = { cols, rows }
    this.opened = Date.now()
    this.data = Buffer.alloc(0)
    this.start = 0
    this.about = 1
    this.ended = null
    this.busy = false
    this.line = ''
    this.past = []
    this.full = false
    this.writers = new Map()
    this.waiting = new Set()
    this.windows = /^[a-z]:/i.test(this.on.home)
    this.prompt()
  }

  get end() { return this.start + this.data.length }
  wake() { for (const go of this.waiting) go(); this.waiting.clear() }
  write(text) {
    this.data = Buffer.concat([this.data, Buffer.from(text)])
    if (this.data.length > KEPT) { const over = this.data.length - KEPT; this.data = this.data.subarray(over); this.start += over }
    this.wake()
  }
  tell() { this.about += 1; this.wake() }
  prompt() {
    const short = this.at === this.on.home ? '~' : this.at
    this.title = this.windows ? this.shell : `${this.on.user}@${this.on.host}: ${short}`
    this.about += 1
    this.write(this.windows ? `PS ${this.at}> ` : `\x1b]0;${this.title}\x07\x1b[1;32m${this.on.user}@${this.on.host}\x1b[0m:\x1b[1;34m${short}\x1b[0m$ `)
  }
  over(code) { this.ended = code; this.busy = false; this.tell() }

  type(text) {
    if (this.ended !== null) return
    if (this.full) {
      for (const [, key] of text.matchAll(/(\x1b(?:\[|O)[A-D]|q|\x03)/g)) {
        if (key === 'q' || key === '\x03') { this.full = false; this.busy = false; this.write('\x1b[?1049l'); this.prompt(); return }
        this.top = Math.max(0, this.top + (key.endsWith('A') ? -1 : key.endsWith('B') ? 1 : 0))
        this.page()
      }
      return
    }
    // Pasted text comes between marks when a shell asks for them; this one does not.
    for (const key of text.match(/\x1b(?:\[|O)[0-9;]*[A-Za-z~]|[^]/gu) ?? []) this.key(key)
  }
  key(key) {
    if (key === '\x03') { this.stop?.(); this.line = ''; this.write('^C\r\n'); this.busy = false; return this.prompt() }
    if (this.busy) return undefined
    if (key === '\x04' && !this.line) { this.write('exit\r\n'); return this.over(0) }
    if (key === '\x0c') { this.write('\x1b[H\x1b[2J'); this.prompt(); return this.write(this.line) }
    if (key === '\r' || key === '\n') { const line = this.line; this.line = ''; this.write('\r\n'); return void this.run(line.trim()) }
    if (key === '\x7f' || key === '\b') { if (this.line) { this.line = this.line.slice(0, -1); this.write('\b \b') } return undefined }
    if (/^\x1b(\[|O)A$/.test(key)) { const last = this.past.at(-1) ?? ''; this.write('\b \b'.repeat(this.line.length) + last); this.line = last; return undefined }
    if (key === '\t') { const word = this.line.split(' ').pop(); const file = FILES.find((name) => word && name.startsWith(word)); if (file) { this.line += file.slice(word.length); this.write(file.slice(word.length)) } return undefined }
    if (key < ' ' || key.startsWith('\x1b')) return undefined
    this.line += key
    return this.write(key)
  }
  page() {
    const { cols, rows } = this.size
    const lines = Array.from({ length: rows - 1 }, (_, i) => `${this.top + i + 1}  a long page, line ${this.top + i + 1}`.slice(0, cols))
    this.write(`\x1b[H\x1b[2J${lines.join('\r\n')}\r\n\x1b[7m${'up and down to read, q to leave'.slice(0, cols)}\x1b[0m`)
  }
  async run(line) {
    if (!line) return this.prompt()
    this.past.push(line)
    const [word, ...rest] = line.split(/\s+/)
    const say = (text) => this.write(text.replaceAll('\n', '\r\n'))
    if (word === 'exit') return this.over(Number(rest[0]) || 0)
    if (word === 'clear' || word === 'cls') say('\x1b[H\x1b[2J\x1b[3J')
    else if (word === 'pwd') say(`${this.at}\n`)
    else if (word === 'cd') {
      const to = rest[0] ?? this.on.home
      const slash = this.windows ? '\\' : '/'
      this.at = to === '..' ? this.at.split(slash).slice(0, -1).join(slash) || slash : /^([/~]|[a-z]:)/i.test(to) ? to.replace('~', this.on.home) : `${this.at.replace(/[\\/]$/, '')}${slash}${to}`
    } else if (word === 'ls' || word === 'dir') say(`${FILES.map((name) => (name.includes('.') ? name : `\x1b[1;34m${name}\x1b[0m`)).join('  ')}\n`)
    else if (word === 'echo') say(`${rest.join(' ')}\n`)
    else if (word === 'seq') for (let i = 1; i <= Math.min(20000, Number(rest[0]) || 10); i += 1) say(`${i}\n`)
    else if (word === 'size') say(`${this.size.cols} x ${this.size.rows}\n`)
    else if (word === 'colours') {
      for (const row of [30, 90]) say(`${Array.from({ length: 8 }, (_, i) => `\x1b[${row + i}m sample \x1b[0m`).join('')}\n`)
      say(`${Array.from({ length: 8 }, (_, i) => `\x1b[${40 + i}m sample \x1b[0m`).join('')}\n\x1b[1mbold\x1b[0m \x1b[2mfaint\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munder\x1b[0m \x1b[7mreverse\x1b[0m\n`)
    } else if (word === 'less') { this.full = true; this.busy = true; this.top = 0; this.write('\x1b[?1049h'); return this.page() }
    else if (word === 'sleep' || word === 'npm') {
      this.busy = true
      let stopped = false
      this.stop = () => { stopped = true }
      if (word === 'npm') {
        say('\n> shop-api@1.4.0 dev\n> vite\n\n')
        await sleep(400)
        if (!stopped) say('  \x1b[1;32mVITE\x1b[0m ready in 312 ms\n\n  Local:   \x1b[36mhttp://localhost:3000/\x1b[0m\n')
        return undefined
      }
      const until = Date.now() + (Number(rest[0]) || 1) * 1000
      while (!stopped && this.ended === null && Date.now() < until) await sleep(50)
      if (stopped || this.ended !== null) return undefined
      this.busy = false
    } else say(`${word}: command not found\n`)
    return this.prompt()
  }

  view() { return { id: this.id, title: this.title, shell: this.shell, folder: this.folder, opened_ms: this.opened, ...this.size, ended: this.ended, busy: this.busy } }
  output(from, more = {}) {
    const afresh = !(from >= this.start && from <= this.end)
    const at = afresh ? this.start : from
    const bytes = this.data.subarray(at - this.start, at - this.start + PART)
    const head = { afresh, from: at, next: at + bytes.length, about: this.about, title: this.title, ...this.size, ended: this.ended, ...more }
    return Buffer.concat([Buffer.from(`${JSON.stringify(head)}\n`), bytes])
  }
  async news(from, about, wait) {
    if (!wait || from === null || from !== this.end || (about !== null && about < this.about)) return
    await new Promise((resolve) => {
      const timer = setTimeout(done, wait)
      const { waiting } = this
      function done() { clearTimeout(timer); waiting.delete(done); resolve() }
      waiting.add(done)
    })
  }
}

export function createMockTerminals() {
  const shells = new Map()
  let slow = 0
  let down = new Set()
  let broken = false
  const of = (machine) => { if (!shells.has(machine)) shells.set(machine, new Map()); return shells.get(machine) }
  const refuse = (status, code, error) => ({ status, body: { error, code } })
  const gone = () => refuse(404, 'gone', 'This terminal is closed.')

  return {
    /** The preview's own controls: answers that take `slow` ms, machines that are `down`, shells that do not start, and a restart. */
    shape(next) {
      if (next.slow !== undefined) slow = next.slow
      if (next.down) { down = new Set(next.down); for (const machine of down) for (const shell of of(machine).values()) shell.wake() }
      if (next.broken !== undefined) broken = next.broken
      if (next.restart) { for (const shell of of(next.restart).values()) shell.wake(); of(next.restart).clear() }
      if (next.open) { const shell = new Shell(next.open, { cols: 80, rows: 24, ...next }); of(next.open).set(shell.id, shell) }
    },
    async answer({ method, path, query, machine, raw }) {
      if (slow) await sleep(slow)
      const away = () => down.has(machine) && { status: 503, body: { error: 'The machine does not answer.' } }
      if (machine === 'old-vps') return { status: 403, body: { error: 'This is not available to your other devices.' } }
      if (away()) return away()
      const all = of(machine)
      const [, , , id, route] = path.split('/')
      if (!id) {
        if (method === 'GET') return { status: 200, body: { terminals: [...all.values()].map((shell) => shell.view()), shells: (MACHINES[machine] ?? HERE).shells } }
        const asked = JSON.parse(raw)
        if (broken) return refuse(500, 'failed', 'The shell did not start: no such program.')
        if (all.size >= 32) return refuse(409, 'too-many', 'There are 32 terminals open on this machine. Close one first.')
        if (asked.folder?.includes('missing')) return refuse(404, 'missing', 'This folder is not there.')
        const shell = new Shell(machine, asked)
        all.set(shell.id, shell)
        return { status: 200, body: shell.view() }
      }
      const shell = all.get(decodeURIComponent(id))
      if (!shell) return gone()
      const number = (name) => (query.has(name) ? Number(query.get(name)) : null)
      if (method === 'DELETE') { all.delete(shell.id); shell.over(shell.ended ?? -1); return { status: 200, body: { ok: true } } }
      if (route === 'size') { const { cols, rows } = JSON.parse(raw); shell.size = { cols, rows }; shell.tell(); if (shell.full) shell.page(); return { status: 200, body: { about: shell.about } } }
      if (route === 'input') {
        const writer = shell.writers.get(query.get('writer')) ?? { next: number('number'), early: new Map() }
        shell.writers.set(query.get('writer'), writer)
        if (number('number') >= writer.next) writer.early.set(number('number'), raw)
        while (writer.early.has(writer.next)) { const part = writer.early.get(writer.next); writer.early.delete(writer.next); writer.next += 1; shell.type(part.toString()) }
        return { status: 200, bytes: shell.output(number('from'), { expects: writer.next }) }
      }
      await shell.news(number('from'), number('about'), number('wait_ms') ?? 0)
      if (away()) return away()
      if (all.get(shell.id) !== shell) return gone()
      return { status: 200, bytes: shell.output(number('from')) }
    },
  }
}
