// What can be done with files: every change, its question when one is needed,
// and the way back.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { toastStore } from '../../toasts.js'
import { fileProblem } from './client.js'
import { drafts } from './drafts.js'
import { openFiles } from './open-files.js'
import { freeName, joinPath, nameOf, samePath } from './paths.js'
import { choiceWord } from './rows.js'
import { HANDS_HOLD, TOO_LARGE, canShow, saveHere, showHere, showWord } from './save-here.js'
import { createSlot } from './slot.js'
import { seesTransfers } from './Transfers.jsx'
import { fromHere, fromMachine, intoHands, intoMachine, transfers } from './transfers.js'

/** What was copied or cut, for every machine's files. */
export const clipboard = createSlot(null)
/** What is being dragged now. */
export const dragged = createSlot(null)

const SLOW_MS = 400
/** Runs `then` for a transfer that ended well. One that failed says so where it can be seen. */
const arrived = (job, say, then) => {
  if (job?.state === 'done') then()
  else if (job?.state === 'failed' && !seesTransfers()) {
    say(`${job.title} did not all arrive`, { body: job.problems[0]?.message, tone: 'red', sticky: true, actions: [{ label: 'Try again', run: () => { void transfers.retry(job.id) } }] })
  }
}

export function useFileActions({ client, machine, path, refresh, local, phone, onSelect, onOpened, onRenamed }) {
  const [naming, setNaming] = useState(null)
  const [question, setQuestion] = useState(null)
  const [works, setWorks] = useState([])
  const [gone, setGone] = useState(() => new Set())
  // On a phone a notice would lie over the files, so it is a line under them.
  const [said, setSaid] = useState(null)
  const here = useRef(false)
  useEffect(() => { here.current = true; return () => { here.current = false } }, [])
  const latest = useRef(null)
  latest.current = { client, machine, path, refresh, local, phone, onSelect, onOpened, onRenamed, naming }

  const act = useMemo(() => {
    const at = () => latest.current
    const say = (title, more) => {
      if (at().phone && here.current) setSaid({ title, ...more })
      else toastStore.push({ title, ...more })
    }
    const unsay = (key) => {
      toastStore.dismissKey(key)
      setSaid((now) => (now?.key === key ? null : now))
    }
    const ask = (about) => new Promise((resolve) => { setQuestion({ ...about, answer: (value) => { setQuestion(null); resolve(value) } }) })
    const failed = (err, doing) => { if (err?.name !== 'AbortError') say(doing, { body: fileProblem(err, at().machine.name), tone: 'red' }) }
    let seq = 0
    // What can still be undone, and on which machine.
    const undoable = new Map()

    // Goes on over there; it shows itself only when it takes a moment.
    async function long(title, run) {
      const id = ++seq
      const stop = new AbortController()
      let shown = false
      const timer = setTimeout(() => { shown = true; setWorks((all) => [...all, { id, title, files: 0, bytes: 0, stop: () => stop.abort() }]) }, SLOW_MS)
      try {
        return await run({ signal: stop.signal, onProgress: ({ files, bytes }) => shown && setWorks((all) => all.map((each) => (each.id === id ? { ...each, files, bytes } : each))) })
      } finally {
        clearTimeout(timer)
        setWorks((all) => all.filter((each) => each.id !== id))
      }
    }

    // Which of them have a name that is taken in `folder`, and what to do then.
    async function settle(there, folder, rows, doing) {
      const { entries } = await there.list(folder)
      const taken = new Map(entries.map((entry) => [entry.name.toLowerCase(), entry]))
      const clashing = rows.filter((row) => taken.has(row.name.toLowerCase()))
      if (!clashing.length) return { rows, choices: {}, over: [] }
      const answer = await ask({ kind: 'clash', rows: clashing, all: rows.length, folder: nameOf(folder), doing })
      if (!answer) return null
      if (answer === 'skip') return { rows: rows.filter((row) => !clashing.includes(row)), choices: {}, over: [] }
      const names = new Set([...entries, ...rows].map((entry) => entry.name))
      const choices = Object.fromEntries(clashing.map((row) => {
        if (answer === 'replace') return [row.name, { name: taken.get(row.name.toLowerCase()).name, replace: true }]
        const name = freeName(row.name, names, row.folder)
        names.add(name)
        return [row.name, { name, replace: false }]
      }))
      return { rows, choices, over: answer === 'replace' ? clashing.map((row) => joinPath(folder, taken.get(row.name.toLowerCase()).name)) : [] }
    }

    async function remove(rows, forGood = false) {
      const { client: there, path: folder } = at()
      const names = rows.map((row) => row.name)
      setGone((was) => new Set([...was, ...names]))
      onSelectNone()
      try {
        const { binned } = await long(`Deleting ${choiceWord(rows)}`, (options) => there.remove(names.map((name) => joinPath(folder, name)), forGood, options))
        await at().refresh()
        if (binned) {
          undoable.set(binned.id, there)
          say(`Deleted ${choiceWord(binned.items.length ? binned.items : rows)}`, {
            key: `files-bin:${binned.id}`,
            body: binned.problem ?? undefined,
            actions: [{ label: 'Undo', run: () => restore(binned.id, there) }],
          })
        }
      } catch (err) {
        await at().refresh()
        if (err?.code === 'no-bin') {
          if (await ask({ kind: 'for-good', rows })) return remove(rows, true)
        } else failed(err, `${choiceWord(rows)} could not be deleted`)
      } finally {
        setGone((was) => new Set([...was].filter((name) => !names.includes(name))))
      }
      return undefined
    }
    const onSelectNone = () => at().onSelect([])

    async function restore(id, there = at().client) {
      try {
        const { paths } = await long('Putting it back', (options) => there.restore(id, options))
        undoable.delete(id)
        unsay(`files-bin:${id}`)
        await at().refresh()
        if (there === at().client && paths.length && samePath(joinPath(at().path, nameOf(paths[0])), paths[0])) at().onSelect(paths.map(nameOf), true)
        return paths
      } catch (err) {
        failed(err, 'It could not be put back')
        return null
      }
    }

    async function emptyBin() {
      const { client: there } = at()
      await there.emptyBin()
      for (const [id, whose] of undoable) if (whose === there) { undoable.delete(id); unsay(`files-bin:${id}`) }
    }

    // On one machine, a copy or a move is its own work, not a transfer.
    async function within({ client: there, folder: from, rows, cut }, folder) {
      if (cut && samePath(from, folder)) return false
      const word = choiceWord(rows)
      try {
        const settled = samePath(from, folder) ? { rows, choices: {}, over: [] } : await settle(there, folder, rows, cut ? 'move' : 'copy')
        if (!settled?.rows.length) return false
        const { over, choices } = settled
        if (over.length) await there.remove(over)
        let paths = settled.rows.map((row) => joinPath(from, row.name))
        if (!cut) paths = (await long(`Copying ${word}`, (options) => there.copy(paths, folder, options))).paths
        else {
          paths = await Promise.all(settled.rows.map((row, i) => (choices[row.name] && !over.length ? there.rename(paths[i], choices[row.name].name) : paths[i])))
          paths = (await long(`Moving ${word}`, (options) => there.move(paths, folder, options))).paths
          if (!over.length && !Object.keys(choices).length) {
            say(`Moved ${word} to ${nameOf(folder)}`, { actions: [{ label: 'Undo', run: () => there.move(paths, from).then(() => at().refresh(), (err) => failed(err, 'It could not be moved back')) }] })
          }
        }
        await at().refresh()
        if (samePath(at().path, folder)) at().onSelect(paths.map(nameOf), true)
      } catch (err) {
        await at().refresh()
        failed(err, `${word} could not be ${cut ? 'moved' : 'copied'}`)
      }
      return true
    }

    // From one machine to another, through this console.
    async function between({ client: from, folder: source, rows, cut, machineName }, to, folder, { show = null, free = false } = {}) {
      const word = choiceWord(rows)
      try {
        let settled
        if (free) {
          const names = new Set((await to.client.list(folder)).entries.map((entry) => entry.name))
          settled = { rows, choices: Object.fromEntries(rows.map((row) => [row.name, { name: freeName(row.name, names, row.folder) }])) }
        } else settled = await settle(to.client, folder, rows, 'copy')
        if (!settled?.rows.length) return false
        transfers.start({ title: `${word} to ${to.name}`, from: machineName, into: to.name }, {
          from: fromMachine(from, source, settled.rows),
          to: intoMachine(to.client, to.key, folder, settled.choices),
          onEnd: (job) => {
            void at().refresh()
            arrived(job, say, () => {
              if (cut) from.remove(settled.rows.map((row) => joinPath(source, row.name))).then(() => at().refresh(), (err) => failed(err, `${word} arrived, but could not be deleted on ${machineName}`))
              const first = joinPath(folder, settled.choices[settled.rows[0].name]?.name ?? settled.rows[0].name)
              say(`${word} ${settled.rows.length === 1 ? 'is' : 'are'} ${show ? 'in Downloads' : `on ${to.name}`}`, {
                actions: [show ? { label: showWord, run: () => showHere(first).catch(() => {}) } : { label: 'Show', run: () => openFiles({ machine: to.id, path: first }) }],
              })
            })
          },
        })
      } catch (err) {
        failed(err, `${word} could not be copied`)
      }
      return true
    }

    return {
      ask,
      restore,
      emptyBin,
      remove,
      newOne: (folder) => setNaming({ kind: 'new', folder }),
      rename: (row) => setNaming({ kind: 'rename', name: row.name }),
      stopNaming: () => setNaming(null),
      async named(name) {
        const { naming: now, client: there, path: folder, machine: on } = at()
        setNaming({ ...now, busy: true, error: null })
        try {
          if (now.kind === 'new') await there.create(folder, name, now.folder ? 'folder' : 'file')
          else {
            await there.rename(joinPath(folder, now.name), name)
            const draft = drafts.read(on.key, joinPath(folder, now.name))
            if (draft) { drafts.write(on.key, joinPath(folder, name), draft); drafts.write(on.key, joinPath(folder, now.name), null) }
          }
          await at().refresh()
          setNaming(null)
          at().onSelect([name], true)
          if (now.kind === 'rename') at().onRenamed(now.name, name)
          else if (!now.folder) at().onOpened(name)
        } catch (err) {
          setNaming({ ...now, busy: false, error: fileProblem(err) })
        }
      },
      take(rows, cut) {
        const { client: there, machine: on, path: folder } = at()
        clipboard.set({ client: there, machine: on.key, machineName: on.name, folder, rows, cut })
      },
      async put(held, folder = at().path) {
        if (!held) return
        const { client: there, machine: on } = at()
        // What was cut can go once. What was copied can be pasted again, but is not offered any more.
        const kept = clipboard.get() === held
        const next = held.cut ? null : { ...held, used: true }
        if (kept) clipboard.set(next)
        const went = held.machine === on.key ? await within({ ...held, client: there }, folder)
          : await between(held, { client: there, id: on.id, key: on.key, name: on.name }, folder)
        if (kept && !went && clipboard.get() === next) clipboard.set(held)
      },
      copyTo: (rows, to, folder) => between({ client: at().client, folder: at().path, rows, machineName: at().machine.name }, to, folder),
      async upload(entries, folder = at().path) {
        if (!entries.length) return
        const { client: there, machine: on } = at()
        const tops = [...new Map(entries.map(({ names, file }) => [names[0], { name: names[0], folder: names.length > 1 || !file, size: file?.size ?? 0 }])).values()]
        const word = choiceWord(tops)
        try {
          const settled = await settle(there, folder, tops, 'upload')
          if (!settled?.rows.length) return
          const goes = new Set(settled.rows.map((row) => row.name))
          transfers.start({ title: `${word} to ${on.name}`, into: on.name }, {
            from: fromHere(entries.filter(({ names }) => goes.has(names[0]))),
            to: intoMachine(there, on.key, folder, settled.choices),
            onEnd: async (job) => {
              await at().refresh()
              arrived(job, say, () => {
                if (at().client === there && samePath(at().path, folder)) at().onSelect(settled.rows.map((row) => settled.choices[row.name]?.name ?? row.name))
                else say(`${word} ${settled.rows.length === 1 ? 'is' : 'are'} on ${on.name}`, { actions: [{ label: 'Show', run: () => openFiles({ machine: on.id, path: joinPath(folder, settled.rows[0].name) }) }] })
              })
            },
          })
        } catch (err) {
          failed(err, `${word} could not be uploaded`)
        }
      },
      async download(rows) {
        const { client: there, machine: on, path: folder, local: here } = at()
        const held = { client: there, folder, rows, machineName: on.name }
        // The app's own computer takes files of any size, straight to its disk.
        if (here) {
          try {
            const downloads = (await here.places()).find((place) => place.name === 'Downloads') ?? (await here.places())[0]
            await between(held, { client: here, id: null, key: 'here', name: 'this computer' }, downloads.path, { show: true, free: true })
            return
          } catch (err) {
            failed(err, `${choiceWord(rows)} could not be downloaded`)
            return
          }
        }
        transfers.start({ title: `${choiceWord(rows)} from ${on.name}`, from: on.name }, {
          from: fromMachine(there, folder, rows),
          to: intoHands(saveHere, { limit: HANDS_HOLD, tooLarge: TOO_LARGE }),
          onEnd: (job) => arrived(job, say, () => {
            if (canShow) say(`${choiceWord(rows)} ${rows.length === 1 ? 'is' : 'are'} in Downloads`, { actions: job.result ? [{ label: showWord, run: () => showHere(job.result).catch(() => {}) }] : undefined })
          }),
        })
      },
    }
  }, [])

  const unsaid = useCallback(() => setSaid(null), [])
  return { act, naming, question, works, gone, said, unsaid }
}
