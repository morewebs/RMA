// The / key, drawn with the line and the grid of the Phosphor icons beside it.
// The startup screen draws the same shape in workspace-boot.html.
export function SlashKey({ size }) {
  return (
    <svg width={size} height={size} viewBox="0 0 256 256" fill="none" stroke="currentColor" strokeWidth="16"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="40" y="40" width="176" height="176" rx="40" /><path d="M148 88l-40 80" />
    </svg>
  )
}
