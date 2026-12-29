import { useEffect, useState } from 'react'
import { nameOf } from './paths.js'

const kept = new Map()
export const forgetProjects = () => kept.clear()

/** The folders of a machine's projects, as `[{ id, name, path }]`. */
export function useProjectFolders(api, machine, online = true) {
  const [state, setState] = useState({ machine, folders: kept.get(machine) ?? null })
  useEffect(() => {
    if (!online) return undefined
    const stop = new AbortController()
    api.projects({ signal: stop.signal }).then((projects) => {
      if (stop.signal.aborted) return
      const folders = (projects ?? []).flatMap(({ id, folders: held }) => (held ?? []).map((path) => ({ id, name: nameOf(path), path })))
      kept.set(machine, folders)
      setState({ machine, folders })
    }, () => {})
    return () => stop.abort()
  }, [api, machine, online])
  return (state.machine === machine ? state.folders : kept.get(machine)) ?? NONE
}
const NONE = Object.freeze([])
