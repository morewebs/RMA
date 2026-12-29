import { TerminalWindow } from '@phosphor-icons/react'
import '../../changes-button.css'

/// A shell in the folder a chat works in, in its header, beside its files.
export default function TerminalButton({ open, onToggle }) {
  return (
    <button type="button" className="chg-open tm-open" aria-expanded={open} aria-label="Terminal" title="Terminal" onClick={onToggle}>
      <TerminalWindow size={16} aria-hidden="true" />
    </button>
  )
}
