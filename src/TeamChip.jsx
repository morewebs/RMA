import { CaretDown } from '@phosphor-icons/react'
import { HarnessMark } from './brand-marks.jsx'
import { usePrivacyMode } from './privacy.js'
import { nameOf, teamGlance } from './team.js'

/// The workers of a chat, as one button in its header: the Apps they run on,
/// how many there are and what they are doing. It turns amber and names the
/// worker when one waits for the user. It opens the card TeamBar draws.
export default function TeamChip({ sessions, chatId, open, onToggle, buttonRef = null }) {
  const privacy = usePrivacyMode()
  const glance = teamGlance(sessions, chatId)
  if (!glance) return null
  const { count, apps, dot, summary, waiting } = glance
  const asks = waiting.length === 1
    ? <><span className="pv">{nameOf(waiting[0])}</span> needs you</>
    : `${waiting.length} need you`
  const said = waiting.length === 1 && !privacy ? `${nameOf(waiting[0])} needs you` : summary
  return (
    <button ref={buttonRef} type="button" className={`cv-team-chip${waiting.length ? ' is-asking' : ''}`} data-team-chip
      aria-expanded={open} aria-label={`Workers (${count}): ${said}`} title={`Workers: ${summary}`} onClick={onToggle}>
      <span className="cv-team-chip-apps" aria-hidden="true">
        {apps.slice(0, 3).map((harness) => <HarnessMark key={harness} harness={harness} size={14} />)}
      </span>
      {dot && <span className={`dot dot--${dot}`} aria-hidden="true" />}
      <span className="cv-team-chip-count">{count}</span>
      <span className="cv-team-chip-text">{waiting.length ? asks : summary}</span>
      <CaretDown size={11} aria-hidden="true" />
    </button>
  )
}
