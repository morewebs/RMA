import { useId, useState } from 'react'
import { CaretUp } from '@phosphor-icons/react'
import MotionFold from './MotionFold.jsx'

const OPEN_KEY = 'openremote-needs-you-open'

function wasOpen() {
  try { return localStorage.getItem(OPEN_KEY) === 'true' } catch { return false }
}

// The chats that wait for the user, in a bar above the footer. It opens upward
// and takes its room from the end of the list, so an approval that arrives
// never moves a row the user is about to press. Each chat also keeps its place
// in the list, with an amber mark.
export default function NeedsYouDock({ count, children }) {
  const [open, setOpen] = useState(wasOpen)
  const listId = useId()
  const toggle = () => {
    setOpen(!open)
    try { localStorage.setItem(OPEN_KEY, String(!open)) } catch { /* This run only. */ }
  }
  return (
    <section className="sb-needs" aria-label="Needs you">
      <button type="button" className="sb-needs-head" aria-expanded={open} aria-controls={listId} onClick={toggle}>
        <span className="sb-mark" data-mark="waiting" aria-hidden="true"><i /></span>
        Needs you
        <CaretUp size={12} aria-hidden="true" className={`sb-needs-caret${open ? ' open' : ''}`} />
        <span className="sb-needs-count">{count}</span>
      </button>
      <MotionFold id={listId} open={open}>
        {open && <div className="sb-needs-list">{children}</div>}
      </MotionFold>
    </section>
  )
}
