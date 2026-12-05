import { useState } from 'react'
import { openPlayStoreForUpdate } from './android-updates.js'
import { openExternal } from './platform.js'

export default function PlayStoreUpdateButton({ className }) {
  const [opening, setOpening] = useState(false)
  const [failed, setFailed] = useState(false)

  const open = async () => {
    setOpening(true)
    setFailed(false)
    try {
      await openPlayStoreForUpdate(openExternal)
    } catch {
      setFailed(true)
    } finally {
      setOpening(false)
    }
  }

  return (
    <span>
      <button type="button" className={className} disabled={opening} onClick={open}>
        {opening ? 'Opening Google Play…' : 'Open Google Play'}
      </button>
      {failed && <span className="pn-detail" role="alert">Could not open Google Play. Try again.</span>}
    </span>
  )
}
