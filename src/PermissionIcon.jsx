import { Hand, ListChecks, MagicWand, PencilSimpleLine, ShieldSlash } from '@phosphor-icons/react'
import { canonicalPermissionId } from './permission-modes.js'

const ICONS = {
  manual: Hand,
  accept_edits: PencilSimpleLine,
  plan: ListChecks,
  auto: MagicWand,
  bypass_permissions: ShieldSlash,
}

/// The mark before a permission's name in the composer, so "Manual" reads as
/// how the App asks and not as one more model. An App's own mode that RMA has
/// no name for gets none.
export default function PermissionIcon({ mode }) {
  const Icon = ICONS[mode] ?? ICONS[canonicalPermissionId(mode)]
  return Icon ? <Icon className="nc-permission-icon" size={14} aria-hidden="true" /> : null
}
