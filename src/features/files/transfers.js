// Files on their way between computers: uploads, downloads and copies from one
// machine to another. They go on while other pages are open, wait while a
// machine is away, and go on from what had arrived.

import { PART, isAway } from './client.js'
import { joinPath } from './paths.js'
import { zipOf } from './zip.js'

const AT_ONCE = 4
const TOLD_MS = 120
/** How long to wait before asking a machine again. */
const WAITS = [1000, 2000, 5000, 10_000, 20_000, 30_000]
const PROBLEMS_KEPT = 50

// An upload is known by what it is, so the same one sent again goes on.
export function transferId(...facts) {
  const text = JSON.stringify(facts)
  let out = ''
  for (const seed of [0, 0x9e3779b9]) {
    let a = 0xdeadbeef ^ seed
    let b = 0x41c6ce57 ^ seed
    for (let i = 0; i < text.length; i += 1) {
      const code = text.charCodeAt(i)
      a = Math.imul(a ^ code, 2654435761)
      b = Math.imul(b ^ code, 1597334677)
    }
    a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909)
    b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909)
    out += (a >>> 0).toString(16).padStart(8, '0') + (b >>> 0).toString(16).padStart(8, '0')
  }
  return out
}

const pause = (ms, signal) => new Promise((resolve, reject) => {
  const stop = () => { clearTimeout(timer); reject(signal.reason) }
  const timer = setTimeout(() => { signal.removeEventListener('abort', stop); resolve() }, ms)
  signal.addEventListener('abort', stop, { once: true })
})

/** Files of this browser or phone, as `[{ names, file }]` or `[{ names }]` for an empty folder. */
export const fromHere = (entries) => async function* here() {
  for (const { names, file } of entries) {
    yield file
      ? { names, size: file.size, modified: file.lastModified, read: async (from, size) => new Uint8Array(await file.slice(from, from + size).arrayBuffer()) }
      : { names, folder: true }
  }
}

/** Files and whole folders of a machine. `rows` are a listing's, `folder` where they are. */
export const fromMachine = (client, folder, rows) => async function* there(signal, patient) {
  async function* walk(at, row, names) {
    const path = joinPath(at, row.name)
    if (!row.folder) {
      yield { names, size: row.size, modified: row.modified_ms, read: (from, size, stop) => client.read(path, from, size, row.modified_ms, stop) }
      return
    }
    yield { names, folder: true }
    const listing = await patient(() => client.list(path, { signal }))
    if (listing.more) throw new Error(`${row.name} has too many files to copy this way.`)
    // A link to a folder could lead back to where it is.
    for (const entry of listing.entries) if (!(entry.folder && entry.link)) yield* walk(path, entry, [...names, entry.name])
  }
  for (const row of rows) yield* walk(folder, row, [row.name])
}

/** Puts files in a folder of a machine. `names` says what each top one is called there. */
export function intoMachine(client, machine, folder, choices = {}) {
  const placed = (names) => [choices[names[0]]?.name ?? names[0], ...names.slice(1)]
  const replaces = (names) => choices[names[0]]?.replace === true
  return {
    async folder(names, patient) {
      const at = placed(names)
      try {
        await patient(() => client.create(joinPath(folder, ...at.slice(0, -1)), at.at(-1), 'folder'))
      } catch (err) {
        if (err?.code !== 'exists') throw err
      }
    },
    async file(item, { signal, patient, arrived }) {
      const path = joinPath(folder, ...placed(item.names))
      const id = transferId(machine, path, item.size, item.modified)
      const replace = replaces(item.names)
      let from = item.size > PART ? Math.min(await patient(() => client.received(path, id, { signal })), item.size) : 0
      arrived(from)
      let lost = false
      do {
        const start = from
        const bytes = await patient(() => item.read(start, Math.min(PART, item.size - start), signal))
        if (!bytes.length && item.size > start) throw new Error('It became shorter meanwhile.')
        let whole
        try {
          whole = await client.send(path, id, start, item.size, replace, bytes, signal)
          lost = false
        } catch (err) {
          if (lost && err?.code === 'exists' && await landed(client, path, item.size, signal)) { arrived(item.size - start); return }
          if (!isAway(err) && err?.code !== 'changed') throw err
          if (err?.code === 'changed' && lost === 'again') throw err
          // Whether that part arrived is not known, so the machine is asked.
          lost = err?.code === 'changed' ? 'again' : true
          const held = await patient(() => client.received(path, id, { signal }), err)
          from = Math.min(held, item.size)
          arrived(from - start)
          continue
        }
        from = start + bytes.length
        arrived(bytes.length)
        if (whole) return
      } while (from < item.size)
    },
    giveUp: (item) => client.giveUp(joinPath(folder, ...placed(item.names)), transferId(machine, joinPath(folder, ...placed(item.names)), item.size, item.modified)).catch(() => {}),
  }
}

const landed = (client, path, size, signal) => client.about(path, { signal }).then((about) => about.size === size, () => false)

/** Holds files until all are in, then hands them over: as they are, or several as one zip. */
export function intoHands(save, { limit, tooLarge }) {
  const held = []
  let total = 0
  return {
    folder: async (names) => { held.push({ names, folder: true }) },
    async file(item, { signal, patient, arrived }) {
      total += item.size
      if (total > limit) throw Object.assign(new Error(tooLarge), { code: 'large', all: true })
      const parts = []
      let from = 0
      while (from < item.size) {
        const start = from
        const bytes = await patient(() => item.read(start, Math.min(PART, item.size - start), signal))
        if (!bytes.length) throw new Error('It became shorter meanwhile.')
        parts.push(bytes)
        from += bytes.length
        arrived(bytes.length)
      }
      held.push({ names: item.names, parts, modified: item.modified })
    },
    async finish(title) {
      const [first] = held
      if (held.length === 1 && first.parts) return save(first.names.at(-1), new Blob(first.parts))
      const name = first.names.length > 0 && held.every((each) => each.names[0] === first.names[0]) ? first.names[0] : title
      return save(`${name}.zip`, zipOf(held))
    },
  }
}

export function createTransfers({ wait = pause, now = Date.now } = {}) {
  let jobs = Object.freeze([])
  let seq = 0
  const listeners = new Set()
  const stops = new Map()
  const works = new Map()
  const publish = (next) => {
    jobs = Object.freeze(next)
    for (const listener of listeners) listener()
  }
  const change = (id, patch) => publish(jobs.map((job) => (job.id === id ? Object.freeze({ ...job, ...patch }) : job)))

  async function run(id) {
    const { from, to, onEnd } = works.get(id)
    const stop = new AbortController()
    stops.set(id, stop)
    const { signal } = stop
    const got = { bytes: 0, files: 0, size: 0, count: 0 }
    const problems = []
    let told = 0
    let away = 0
    const tell = (force = false) => {
      if (!force && now() - told < TOLD_MS) return
      told = now()
      change(id, { ...got, state: away ? 'waiting' : 'running' })
    }
    // Asks until it is answered. Only a refusal, or Stop, ends it.
    const patient = async (ask, missed = null) => {
      let miss = missed
      for (let tries = 0; ; tries += 1) {
        if (miss) {
          away += 1
          tell(true)
          try {
            await wait(WAITS[Math.min(tries - (missed ? 0 : 1), WAITS.length - 1)], signal)
          } finally {
            away -= 1
          }
        }
        signal.throwIfAborted()
        try {
          const answer = await ask()
          if (miss) tell(true)
          return answer
        } catch (err) {
          if (signal.aborted || !isAway(err)) throw err
          miss = err
        }
      }
    }
    try {
      const files = []
      for await (const item of from(signal, patient)) {
        if (item.folder) await to.folder(item.names, patient)
        else {
          files.push(item)
          got.count += 1
          got.size += item.size
          tell()
        }
      }
      tell(true)
      // One large file at a time, and small ones beside it.
      const large = files.filter((item) => item.size > PART)
      const small = files.filter((item) => item.size <= PART)
      const next = (first, second) => () => first.shift() ?? second.shift()
      const worker = async (take) => {
        for (let item = take(); item; item = take()) {
          signal.throwIfAborted()
          let arrived = 0
          try {
            await to.file(item, { signal, patient, arrived: (bytes) => { arrived += bytes; got.bytes += bytes; tell() } })
            got.bytes += item.size - arrived
            got.files += 1
          } catch (err) {
            if (signal.aborted || err?.all) throw err
            got.bytes -= arrived
            problems.push({ item, name: item.names.join('/'), message: err?.message ?? 'It could not be copied.' })
          }
          tell()
        }
      }
      await Promise.all([worker(next(large, small)), ...Array.from({ length: AT_ONCE - 1 }, () => worker(next(small, [])))])
      const result = problems.length ? null : await to.finish?.(jobs.find((job) => job.id === id)?.title)
      change(id, { ...got, state: problems.length ? 'failed' : 'done', problems: problems.slice(0, PROBLEMS_KEPT).map(({ name, message }) => ({ name, message })), failed: problems.length, result: result ?? null })
      if (problems.length) works.set(id, { ...works.get(id), from: async function* again() { yield* problems.map(({ item }) => item) } })
    } catch (err) {
      stop.abort(err)
      if (signal.reason === STOPPED) publish(jobs.filter((job) => job.id !== id))
      else change(id, { ...got, state: 'failed', problems: [{ name: null, message: err?.message ?? 'It could not be copied.' }], failed: 1 })
    } finally {
      stops.delete(id)
    }
    const job = jobs.find((each) => each.id === id)
    onEnd?.(job ?? null)
    if (job?.state === 'done') {
      works.delete(id)
      publish(jobs.filter((each) => each.id !== id))
    }
  }

  return {
    get: () => jobs,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    /**
     * `about` is what the job says of itself: `{ title, place }`. `from` and
     * `to` are one of those above. `onEnd` hears the job, or null when stopped.
     */
    start(about, { from, to, onEnd = null }) {
      const id = ++seq
      works.set(id, { from, to, onEnd })
      publish([...jobs, Object.freeze({ ...about, id, state: 'running', bytes: 0, files: 0, size: 0, count: 0, problems: [], failed: 0 })])
      return { id, ended: run(id) }
    },
    /** Sends again what did not arrive. */
    retry(id) {
      if (!works.has(id) || stops.has(id)) return null
      change(id, { state: 'running', bytes: 0, files: 0, size: 0, count: 0, problems: [], failed: 0 })
      return run(id)
    },
    /** Ends one, or puts away one that failed. */
    stop(id) {
      const stop = stops.get(id)
      if (stop) return stop.abort(STOPPED)
      works.delete(id)
      publish(jobs.filter((job) => job.id !== id))
    },
  }
}

const STOPPED = new DOMException('Stopped', 'AbortError')

export const transfers = createTransfers()
