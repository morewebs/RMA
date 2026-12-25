// One glyph per Settings page, by group id: the desktop rail, the phone
// directory and the web console's rail all draw from here.

import {
  Archive, Bell, ChartBar, ChatCircle, Cube, Database, Desktop, FolderSimple, Globe, Info, Keyboard, Moon, Palette, PictureInPicture, Plugs, Power, Pulse, PuzzlePiece, SidebarSimple, SlidersHorizontal, SpeakerHigh, TerminalWindow, Timer, TreeStructure, UserCircle,
} from '@phosphor-icons/react'
import { FEATURE_CATEGORY_ICONS } from './features/settings-sections.jsx'

export const CATEGORY_ICONS = {
  preferences: Palette,
  sidebar: SidebarSimple,
  startup: Power,
  notifications: Bell,
  sounds: SpeakerHigh,
  'quiet-hours': Moon,
  island: PictureInPicture,
  focus: Timer,
  keyboard: Keyboard,
  chats: ChatCircle,
  projects: FolderSimple,
  archived: Archive,
  recap: ChartBar,
  integrations: TerminalWindow,
  'integration-mode': SlidersHorizontal,
  agents: TreeStructure,
  models: Cube,
  'mcp-servers': Plugs,
  'machine-mcp': Desktop,
  plugins: PuzzlePiece,
  browser: Globe,
  'browser-data': Database,
  account: UserCircle,
  support: Info,
  diagnostics: Pulse,
  // A group a feature folder adds names its glyph in its settings.js.
  ...FEATURE_CATEGORY_ICONS,
}
