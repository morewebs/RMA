// The / of a message box and the commands behind it, with the line and the grid
// of the Phosphor icons beside it. Two strokes lie on each other as the slash and
// open into a close mark with the menu (slash-menu.css). The startup screen draws
// the same shape in workspace-boot.html.
export function SlashKey({ size }) {
  return (
    <svg className="slash-key" width={size} height={size} viewBox="0 0 256 256" fill="none" stroke="currentColor"
      strokeWidth="16" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path className="slash-key-cross" d="M112 40L56 216" /><path className="slash-key-line" d="M112 40L56 216" />
      <path className="slash-key-list" d="M144 96H224M124 160H188" />
    </svg>
  )
}
