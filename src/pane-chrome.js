// A pane in a split has one bar, and the chat inside it puts its own controls
// there. SplitArea owns the bar and hands its slot down through this context;
// ChatHeader draws into it with a portal. Undefined means there is no pane
// bar (one chat on screen, a phone, a pop-out), so the chat draws its own.

import { createContext } from 'react'

export const PaneSlotContext = createContext(undefined)
