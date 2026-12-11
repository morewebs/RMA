import ViewBoundary from './ViewBoundary.jsx'
import './workspace-pane.css'

export default function WorkspacePane({ onNewChat, children }) {
  return (
    <ViewBoundary onNewChat={onNewChat}>
      <div className="workspace-pane-view">{children}</div>
    </ViewBoundary>
  )
}
