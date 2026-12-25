// One glyph per Settings page, by group id: the desktop rail, the phone
// directory and the web console's rail all draw from here.

import {
  AppWindow, Archive, Bell, ChartBar, ChatCircle, ClockCounterClockwise, Cube, Database, Desktop, FolderSimple, Globe, Info, Keyboard, Microphone, Moon, Palette, PictureInPicture, Plugs, Power, Pulse, PuzzlePiece, SidebarSimple, SlidersHorizontal, SpeakerHigh, TerminalWindow, Timer, TreeStructure, UserCircle,
} from '@phosphor-icons/react'
import { FEATURE_CATEGORY_ICONS } from './features/settings-sections.jsx'

export const CATEGORY_ICONS = {
  account: UserCircle,
  preferences: Palette,
  sidebar: SidebarSimple,
  startup: Power,
  window: AppWindow,
  notifications: Bell,
  sounds: SpeakerHigh,
  'quiet-hours': Moon,
  island: PictureInPicture,
  focus: Timer,
  keyboard: Keyboard,
  chats: ChatCircle,
  projects: FolderSimple,
  archived: Archive,
  'native-history': ClockCounterClockwise,
  recap: ChartBar,
  integrations: TerminalWindow,
  'integration-mode': SlidersHorizontal,
  agents: TreeStructure,
  models: Cube,
  voice: Microphone,
  'mcp-servers': Plugs,
  plugins: PuzzlePiece,
  browser: Globe,
  'browser-data': Database,
  'machine-mcp': Desktop,
  diagnostics: Pulse,
  support: Info,
  // A group a feature folder adds names its glyph in its settings.js.
  ...FEATURE_CATEGORY_ICONS,
}
