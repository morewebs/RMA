import { useState } from 'react'
import { openExternal } from './platform.js'

const site = 'https://openremote.moreweb.space'

const links = [
  { id: 'cloud-privacy', path: '/privacy', title: 'Privacy policy', detail: 'How OpenRemote handles account and device data.' },
  { id: 'cloud-terms', path: '/terms', title: 'Terms of service', detail: 'The terms for OpenRemote Cloud.' },
  { id: 'cloud-account-deletion', path: '/delete-account', title: 'Account deletion', action: 'Delete account', detail: 'Delete your shared moreweb account and associated cloud data.' },
]

function LegalRow({ id, path, title, detail, action }) {
  const [failed, setFailed] = useState(false)
  const url = site + path
  const open = async () => {
    try {
      setFailed(!await openExternal(url))
    } catch {
      setFailed(true)
    }
  }
  return (
    <div className="pn-row" data-stg={id}>
      <div>
        <div className="pn-name">{title}</div>
        <div className="pn-detail">{detail}</div>
        {failed && <div className="pn-error" role="alert">Could not open the browser. Open {url} in your browser.</div>}
      </div>
      <button type="button" className="pn-btn" aria-label={action ?? title} onClick={open}>{action ?? 'Open'}</button>
    </div>
  )
}

export default function CloudLegalSettings() {
  return links.map((link) => <LegalRow key={link.id} {...link} />)
}
