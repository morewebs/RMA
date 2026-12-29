import { FolderOpen } from '@phosphor-icons/react'
import '../../changes-button.css'

/// The folder a chat works in, in its header, beside its changes.
export default function FilesButton({ open, onToggle }) {
  return (
    <button type="button" className="chg-open fm-open" aria-expanded={open} aria-label="Files" title="Files" onClick={onToggle}>
      <FolderOpen size={16} aria-hidden="true" />
    </button>
  )
}
