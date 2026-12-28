import { PIECE } from './Splash.jsx'

// The / of a message box, inside one piece of RMA's mark, with the line weight
// of the Phosphor icons beside it. Two strokes lie on each other as the slash and
// open into a close mark with the menu (slash-menu.css). The startup screen draws
// the same shape in workspace-boot.html.
export function SlashKey({ size }) {
  return (
    <svg className="slash-key" width={size} height={size} viewBox="88 88 150 150" fill="none" stroke="currentColor"
      strokeWidth="9.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={PIECE} /><path className="slash-key-cross" d="M181 121L145 193" /><path className="slash-key-line" d="M181 121L145 193" />
    </svg>
  )
}
