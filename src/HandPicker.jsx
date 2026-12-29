import { useState } from 'react'
import { MOST_HANDS } from './share-chat.js'

/** The people a chat can be handed to, to tick. `chosen` is a set of account ids. */
export default function HandPicker({ people, chosen, disabled, onChange }) {
  const [query, setQuery] = useState('')
  const wanted = query.trim().toLowerCase()
  const shown = wanted ? people.filter(({ email }) => email.toLowerCase().includes(wanted)) : people
  const toggle = (id) => {
    const next = new Set(chosen)
    if (!next.delete(id)) next.add(id)
    onChange(next)
  }
  return (
    <fieldset className="sh-hands" disabled={disabled}>
      <legend>Let someone continue it for you</legend>
      {people.length > 6 && (
        <input className="sh-find" type="search" value={query} placeholder={`Search ${people.length} people`} aria-label="Search people"
          onChange={(event) => setQuery(event.target.value)} />
      )}
      <ul className="sh-people" data-long={people.length > 6 ? '' : undefined}>
        {shown.map(({ account_id: id, email }) => (
          <li key={id}>
            <label className="sh-person">
              <input type="checkbox" checked={chosen.has(id)} disabled={!chosen.has(id) && chosen.size >= MOST_HANDS} onChange={() => toggle(id)} />
              <span className="pv">{email}</span>
            </label>
          </li>
        ))}
        {!shown.length && <li className="sh-nobody">No one by that name.</li>}
      </ul>
    </fieldset>
  )
}
