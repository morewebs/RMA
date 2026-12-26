// The icon of each of the console's own sidebar places. A plain module, so the
// build can draw the startup screen with the same ones (vite.workspace-boot.js).
import {
  CalendarDots, Desktop, GitPullRequest, Globe, Kanban, PuzzlePiece, Robot,
} from '@phosphor-icons/react'

export const TOOL_ICONS = {
  bots: Robot,
  board: Kanban,
  issues: GitPullRequest,
  automations: CalendarDots,
  skills: PuzzlePiece,
  browser: Globe,
  machines: Desktop,
}
