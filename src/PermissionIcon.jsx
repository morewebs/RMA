import { Hand, ListChecks, MagicWand, PencilSimpleLine, ShieldSlash } from '@phosphor-icons/react'
import { canonicalPermissionId } from './permission-modes.js'

const ICONS = {
  manual: Hand,
  accept_edits: PencilSimpleLine,
  plan: ListChecks,
  auto: MagicWand,
  bypass_permissions: ShieldSlash,
}

/// The mark before a permission's name in the composer and its menu, so
/// "Manual" reads as how the App asks and not as one more model. An App's
/// own mode that RMA has no name for gets none.
export default function PermissionIcon({ mode }) {
  const Icon = ICONS[mode] ?? ICONS[canonicalPermissionId(mode)]
  return Icon ? <Icon className="nc-permission-icon" size={14} aria-hidden="true" /> : null
}

/// A permission picker row: translated rows carry their canonical mode,
/// while an App's own rows keep their wire word. Other rows get no mark.
export function permissionPickerIcon(item) {
  return <PermissionIcon mode={item.canonical ?? item.id} />
}
