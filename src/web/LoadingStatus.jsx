import './loading.css'

export default function LoadingStatus({
  children = 'Loading...',
  full = false,
  pane = false,
}) {
  const variant = full
    ? ' web-loading--full'
    : pane
      ? ' web-loading--pane'
      : ''
  return (
    <div className={`web-loading${variant}`} role="status" aria-live="polite">
      <span className="web-loading-spinner" aria-hidden="true" />
      <span className="web-loading-text">{children}</span>
    </div>
  )
}
