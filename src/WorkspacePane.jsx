import ViewBoundary from './ViewBoundary.jsx'
import { followSelection } from './surface-motion.js'
import './workspace-pane.css'

export default function WorkspacePane({ onNewChat, children }) {
  return (
    <ViewBoundary onNewChat={onNewChat}>
      <div className="workspace-pane-view" onClickCapture={followSelection}>{children}</div>
    </ViewBoundary>
  )
}
