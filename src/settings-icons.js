// One glyph per Settings page, by group id: the desktop rail, the phone
// directory and the web console's rail all draw from here.

import {
  AppWindow, Bell, ChatText, Cube, Desktop, FolderSimple, Globe, Info, Keyboard, Palette, PictureInPicture, Plugs, PlugsConnected, PuzzlePiece, SidebarSimple, TerminalWindow, Timer, TreeStructure, UserCircle,
} from '@phosphor-icons/react'
import { FEATURE_CATEGORY_ICONS } from './features/settings-sections.jsx'

export const CATEGORY_ICONS = {
  account: UserCircle,
  preferences: Palette,
  sidebar: SidebarSimple,
  startup: AppWindow,
  notifications: Bell,
  island: PictureInPicture,
  focus: Timer,
  keyboard: Keyboard,
  projects: FolderSimple,
  integrations: TerminalWindow,
  agents: TreeStructure,
  models: Cube,
  'mcp-servers': Plugs,
  plugins: PuzzlePiece,
  context: ChatText,
  browser: Globe,
  'machine-mcp': Desktop,
  'connected-apps': PlugsConnected,
  support: Info,
  // A group a feature folder adds names its glyph in its settings.js.
  ...FEATURE_CATEGORY_ICONS,
}
