import { useState } from 'react'

/** A list row. One that arrives after the page has drawn opens its own space. */
export default function Row({ className, keep, open, settled, children }) {
  const [fresh] = useState(() => settled.current)
  return (
    <li className={className} data-keep={keep} data-open={open || undefined} data-fresh={fresh || undefined}>
      <div className="mm-fold">{children}</div>
    </li>
  )
}
