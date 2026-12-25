import { useState } from 'react'
import { ArrowSquareOut } from '@phosphor-icons/react'
import { openExternal } from './platform.js'

const site = 'https://rma.moreweb.space'

const links = [
  { id: 'cloud-privacy', path: '/privacy', title: 'Privacy policy', detail: 'How RMA handles account and device data.' },
  { id: 'cloud-terms', path: '/terms', title: 'Terms of service', detail: 'The terms for RMA Cloud.' },
  { id: 'cloud-account-deletion', path: '/delete-account', title: 'Request account deletion', detail: 'Ask BORATECH to delete your shared moreweb account, not just RMA.' },
]

function LegalRow({ id, path, title, detail }) {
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
      <button type="button" className="pn-btn" aria-label={title} onClick={open}>Open <ArrowSquareOut size={13} aria-hidden="true" /></button>
    </div>
  )
}

export default function CloudLegalSettings() {
  return links.map((link) => <LegalRow key={link.id} {...link} />)
}
