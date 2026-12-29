import {
  Archive, ArrowClockwise, ArrowsClockwise, ArrowSquareOut, ArrowUUpLeft, ChartDonut, CloudArrowUp, Copy, Desktop, Folders, Info, PencilSimple, TextT, TrashSimple, UserCircle, UsersThree,
} from '@phosphor-icons/react'
import { chatMenu } from './chat-menu.js'

const ICONS = {
  popout: ArrowSquareOut, rename: PencilSimple, 'new-title': ArrowsClockwise, move: Folders, leave: Desktop, refresh: ArrowClockwise, revert: ArrowUUpLeft,
  'copy-clean': Copy, copy: Copy, 'copy-title': TextT, context: ChartDonut, details: Info, account: UserCircle,
  share: UsersThree, sync: CloudArrowUp, archive: Archive, delete: TrashSimple,
}

/** The chat's list as ContextMenu rows. */
export const chatMenuItems = (actions) => chatMenu(actions).map((item) => {
  const Icon = ICONS[item.id]
  return Icon ? { ...item, icon: <Icon size={14} aria-hidden="true" /> } : item
})
