// "Open beside chat" under a reply that names a dev server, wherever the
// chat runs: a site of another machine is opened on this computer first.

import { useEffect, useRef, useState } from 'react'
import { Globe } from '@phosphor-icons/react'
import { isMobile } from './platform.js'
import { visit } from './visit-site.js'

/** `machine` is null for a chat of this computer. */
export default function SiteButtons({ servers, chatId, machine = null, name = null }) {
  const [opening, setOpening] = useState(null)
  const here = useRef(true)
  useEffect(() => { here.current = true; return () => { here.current = false } }, [])
  const open = async (url) => {
    if (opening !== null) return
    setOpening(url)
    await visit(url, { machine, name, chatId, beside: true })
    if (here.current) setOpening(null)
  }
  return (
    <div className="cv-dev-row">
      {servers.slice(0, 3).map((server) => (
        <button key={server.url} type="button" className="cv-dev-chip" aria-disabled={opening !== null || undefined} aria-busy={opening === server.url || undefined}
          onClick={() => open(server.url)} title={`Open ${server.url}${machine ? `, which runs on ${name},` : ''} ${isMobile ? 'here' : 'beside this chat'}`}>
          <Globe size={12} aria-hidden="true" />
          <span className="cv-dev-host">{server.host === '0.0.0.0' ? 'localhost' : server.host}:{server.port}</span>
          {isMobile ? 'Open' : 'Open beside chat'}
        </button>
      ))}
    </div>
  )
}
