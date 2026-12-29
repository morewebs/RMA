// What listens on a machine: the sites of its projects, and the other programs
// behind one press.

import { useCallback, useEffect, useState } from 'react'
import { Globe } from '@phosphor-icons/react'
import { opensSites, visit } from '../visit-site.js'
import { Part, Row } from './parts.jsx'
import { sitesOf } from './sites-of.js'

const AGAIN_MS = 10_000

/** `machine` is null for this computer. Machines with an older RMA have no list, and show nothing. */
export default function MachineSites({ api, machine, name }) {
  const [ports, setPorts] = useState([])
  const [all, setAll] = useState(false)
  const [opening, setOpening] = useState(null)
  const look = useCallback(async () => {
    try {
      const answer = await api.call('GET', '/machine/ports')
      return answer?.ports ?? []
    } catch {
      return null
    }
  }, [api])
  useEffect(() => {
    let gone = false
    let timer = null
    const ask = async () => {
      const found = document.hidden ? null : await look()
      if (gone) return
      if (found) setPorts(found)
      timer = setTimeout(ask, AGAIN_MS)
    }
    void ask()
    return () => { gone = true; clearTimeout(timer) }
  }, [look])

  const { sites, others } = sitesOf(ports)
  if (!sites.length && !others.length) return null
  const open = async (port) => {
    setOpening(port)
    await visit(`http://localhost:${port}/`, { machine, name, beside: true })
    setOpening(null)
  }
  const row = ({ port, title, about }) => (
    <Row key={port} mark={<Globe size={20} />} name={<span className="pv">{title}</span>} meta={about}
      {...(opensSites() ? { action: 'Open', onOpen: () => open(port), disabled: opening === port, 'aria-label': `Open ${title}, ${about}` } : {})} />
  )
  return (
    <Part title="Open ports">
      {sites.map(row)}
      {all && others.map(row)}
      {others.length > 0 && (
        <button type="button" className="mc-do is-quiet mc-others" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? 'Show fewer' : `Show ${others.length}${sites.length ? ' other' : ''} ${others.length === 1 ? 'program' : 'programs'}`}
        </button>
      )}
    </Part>
  )
}
