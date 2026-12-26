import { useMemo } from 'react'
import { GitDiff } from '@phosphor-icons/react'
import { changedFileCount } from './changes.js'
import './changes-button.css'

/// The chat's changes, in its header: how many files its App changed, and the
/// way into them. The count has its room before there is one, so its first
/// file moves nothing.
export default function ChangesButton({ chat, open, onToggle }) {
  const count = useMemo(() => changedFileCount(chat.timeline), [chat.timeline])
  const said = count === 0 ? 'Changes' : `Changes: ${count} ${count === 1 ? 'file' : 'files'}`
  return (
    <button type="button" className="chg-open" aria-expanded={open} aria-label={said} title={said} onClick={onToggle}>
      <GitDiff size={16} aria-hidden="true" />
      <span className="chg-open-count" aria-hidden="true">{count > 99 ? '99+' : count || ''}</span>
    </button>
  )
}
