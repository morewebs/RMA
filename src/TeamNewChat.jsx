import { useId, useState } from 'react'
import { ArrowUp, CaretDown } from '@phosphor-icons/react'
import PickerMenu from './PickerMenu.jsx'
import { isMobile } from './platform.js'
import './newchat.css'
import './composer.css'

export default function TeamNewChat({ directory, onManage }) {
  const statusId = useId()
  const [pickerOpen, setPickerOpen] = useState(false)
  const { teams, selected, selectTeam, draft, setDraft, state } = directory
  const status = selected
    ? 'Team chat isn’t available yet. You can draft a task here, but it won’t be sent to a personal App.'
    : state?.error ?? (state ? 'Create or join a team to use this workspace.' : 'Checking team access…')

  return (
    <div className={`newchat team-newchat${isMobile ? ' is-phone' : ''}`}>
      <div className="nc-welcome">
        <h1 className="nc-greeting">{selected ? `New chat in ${selected.name}` : 'New team chat'}</h1>
      </div>
      <div className="nc-box">
        <textarea
          key={selected?.id}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          aria-label="Describe the team task"
          aria-describedby={statusId}
          placeholder="Describe the task"
          disabled={!selected}
          rows={isMobile ? 1 : undefined}
        />
        <div className="nc-foot">
          <div className="nc-pickers">
            {selected && (
              <button type="button" className="nc-meta team-composer-select" aria-label={`Team: ${selected.name}`}
                aria-haspopup="listbox" aria-expanded={pickerOpen} onClick={() => setPickerOpen((open) => !open)}>
                <span>{selected.name}</span><CaretDown size={12} />
              </button>
            )}
            {selected && pickerOpen && (
              <PickerMenu label="Team" searchPlaceholder="Search teams" items={teams} selectedId={selected.id}
                portal onClose={() => setPickerOpen(false)} onChoose={(id) => {
                  selectTeam(id)
                  setPickerOpen(false)
                }} />
            )}
            <button type="button" className="nc-meta" disabled>No team App</button>
          </div>
          <div className="nc-send-group">
            <button type="button" className="nc-send" disabled aria-label="Start team chat" aria-describedby={statusId}>
              <ArrowUp size={16} weight="bold" />
            </button>
          </div>
        </div>
      </div>
      <div className="nc-under">
        <p id={statusId} className="nc-auth-note" role="status">{status}</p>
        <button type="button" className="nc-auth-btn" onClick={onManage}>Team management</button>
      </div>
    </div>
  )
}
