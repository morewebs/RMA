import './loading-indicator.css'
import { PanelSkeleton } from './web/ConsoleSkeleton.jsx'

export default function LoadingIndicator({ label, size = 'normal', className = '', skeleton = false }) {
  if (skeleton && globalThis.window?.__OPENREMOTE_WEB__) return <PanelSkeleton label={label} className={className} />
  return (
    <div className={`ui-loading ${className}`.trim()} role="status" data-size={size}>
      <span className="ui-loading-ring" aria-hidden="true" />
      <span className="ui-loading-label">{label}</span>
    </div>
  )
}
