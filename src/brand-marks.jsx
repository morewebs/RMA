// The harnesses' real brand marks, as inline SVG geometry. Each is the
// actual logo its own users know it by, verbatim from its owner's own
// published asset, normalized to a common component (no redraws, no
// reinterpretation). Each keeps its own official color - a mark in a
// stranger's grey stops being that mark. Rendered at identification
// sizes only; every mark stays a trademark of its owner.
//
//   claude     Anthropic's asterisk - simple-icons' official path
//   codex      the blue app mark shipped with OpenAI's Codex desktop app
//   grok       xAI's mark - wikimedia commons XAI-Logo.svg, the four
//              polygons verbatim, scaled to 24
//   pi         the pi coding agent's block glyph - pi.dev's own
//              logo-auto.svg, its three color paths verbatim
//   opencode   OpenCode's mark - simple-icons' official path
//   agy        Antigravity's wave - the shape path from its own favicon
//   kilo       Kilo Code's mark - console/kilo-logo.svg from the CLI release
//   freebuff   Freebuff's mark - two green geometric polygons

import { siClaudecode, siOpencode } from 'simple-icons'
import codexUrl from './assets/codex.png'

// simple-icons dropped the OpenAI mark in v12; this is their last
// published official path (v11.6.0), byte for byte. Shared with the
// model marks - the hexapod is OpenAI's, wherever it renders.
export const OPENAI_PATH =
  'M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z'

// xAI's four-polygon mark, verbatim from wikimedia commons - shared
// with the model marks (Grok models carry the same company mark).
export const XAI_POLYGONS = [
  '0.12 182.71 234.14 516.92 338.15 516.92 104.13 182.71 0.12 182.71',
  '0 516.92 104.08 516.92 156.08 442.67 104.04 368.34 0 516.92',
  '466.04 0 361.96 0 182.1 256.86 234.15 331.18 466.04 0',
  '380.78 516.92 466.04 516.92 466.04 37.16 380.78 158.92 380.78 516.92',
]

export const FREEBUFF_POLYGONS = [
  '77.18 12.74 77.18 32.04 19.3 32.04 19.3 89.93 0 89.93 0 12.74 77.18 12.74',
  '63.62 37.63 63.62 56.93 44.32 56.93 44.32 89.93 25.03 89.93 25.03 37.63 63.62 37.63',
]

// One mark: full-bleed svg that fills the box the parent sizes. The
// fill comes from the mark's own CSS color variable (each mark sets
// --mark), not currentColor - a brand color is part of the mark.
function Mark({ viewBox, color, children, title }) {
  return (
    <svg
      className="brand-mark"
      viewBox={viewBox}
      style={{ '--mark': color }}
      role="img"
      aria-label={title}
    >
      {children}
    </svg>
  )
}

export function ClaudeMark() {
  // #D97757 - Anthropic's own terracotta (simple-icons' official hex).
  return (
    <Mark viewBox="0 0 24 24" color="#D97757" title="Claude Code">
      <path fill="var(--mark)" d={siClaudecode.path} />
    </Mark>
  )
}

function ImageMark({ src, title }) {
  return <img className="brand-mark" src={src} alt={title} />
}

export function CodexMark() {
  return <ImageMark src={codexUrl} title="Codex" />
}

export function GrokMark() {
  // xAI renders its mark black-on-light or white-on-dark (x.ai itself
  // is dark with a white mark). White it is.
  return (
    <Mark viewBox="0 0 466.04 516.93" color="#FFFFFF" title="Grok Build">
      <g fill="var(--mark)">
        {XAI_POLYGONS.map((points) => (
          <polygon key={points} points={points} />
        ))}
      </g>
    </Mark>
  )
}

export function PiMark() {
  // pi.dev's own block glyph - the three colors are the mark, so this
  // one keeps them. The viewBox is cropped to the glyph's own bounds:
  // pi.dev's 800x800 canvas centers it with wide margins, which left
  // the mark smaller than its neighbors.
  return (
    <svg
      className="brand-mark"
      viewBox="165.29 165.29 469.43 469.43"
      role="img"
      aria-label="Pi Agent"
    >
      <path fill="#F09082" d="M165.29 165.29H517.36V400H400V282.65H165.29Z" />
      <path fill="#4D9ABF" d="M165.29 282.65H282.65V400H400V517.36H282.65V634.72H165.29Z" />
      <path fill="#F1BE58" d="M517.36 400H634.72V634.72H517.36Z" />
    </svg>
  )
}

export function OpencodeMark() {
  // OpenCode's own mark is black; white is its dark-mode rendition.
  return (
    <Mark viewBox="0 0 24 24" color="#FFFFFF" title="OpenCode">
      <path fill="var(--mark)" d={siOpencode.path} />
    </Mark>
  )
}

export function AntigravityMark() {
  // The wave in Antigravity's own blue. The viewBox is cropped to the
  // path's own bounds - its favicon's 136x136 box exists for the
  // background disc, and the wave occupies only the middle of it, so
  // the full box left the mark visibly smaller than its neighbors.
  return (
    <Mark viewBox="10 17 88 80" color="#3186FF" title="Antigravity">
      <path
        fill="var(--mark)"
        d="M89.6992 93.695C94.3659 97.195 101.366 94.8617 94.9492 88.445C75.6992 69.7783 79.7825 18.445 55.8659 18.445C31.9492 18.445 36.0325 69.7783 16.7825 88.445C9.78251 95.445 17.3658 97.195 22.0325 93.695C40.1159 81.445 38.9492 59.8617 55.8659 59.8617C72.7825 59.8617 71.6159 81.445 89.6992 93.695Z"
      />
    </Mark>
  )
}

export function KiloMark() {
  return (
    <Mark viewBox="0 0 512 512" color="#FAF74F" title="Kilo Code">
      <path d="M512 0H0V512H512V0Z" fill="black" />
      <path fill="var(--mark)" d="M322 377H377V421H307.857L278 391.143V322H322V377ZM421 307.857L391.143 278H322V322L377 322V377H421V307.857ZM234 278H190V322H234V278ZM91 391.143L120.857 421H234V377H135V278H91V391.143ZM371.172 189.999V120.856L341.315 90.9995H278V135H327.172V189.999H278V233.999H421V189.999H371.172ZM135 91H91V233.999H135V184.5H190V233.999H234V184.5L190 140.5H135V91ZM234 91H190V140.5H234V91Z" />
    </Mark>
  )
}

export function FreebuffMark() {
  return (
    <Mark viewBox="0 12.74 77.18 77.19" color="#7CFF3F" title="Freebuff">
      <g fill="var(--mark)">
        {FREEBUFF_POLYGONS.map((points) => (
          <polygon key={points} points={points} />
        ))}
      </g>
    </Mark>
  )
}

// The registry: harness id -> its real mark, plus an optical size
// factor. The boxes are equal; the ink is not - solid-ink marks (pi's
// blocks, the hexapod) read bigger than airy ones (Antigravity's wave,
// the asterisk's strokes) at the same box. The factor scales the mark
// inside its box so the ink lands visually equal across the set; it is
// optical balancing only, never a redraw.
const MARKS = {
  // Scale up airy marks and compensate for transparent padding in Codex's image.
  claude: { M: ClaudeMark, optical: 1.15 },
  codex: { M: CodexMark, optical: 1.12 },
  grok: { M: GrokMark, optical: 1.1 },
  pi: { M: PiMark, optical: 0.9 },
  opencode: { M: OpencodeMark, optical: 1 },
  agy: { M: AntigravityMark, optical: 1.08 },
  kilo: { M: KiloMark, optical: 1 },
  freebuff: { M: FreebuffMark, optical: 1.0 },
}

// A harness this build has no mark for - one an installed plugin provides -
// gets a quiet monogram tile instead: the id's first letter, in the console's
// own grey. A borrowed mark would claim an identity the harness does not have,
// and no mark at all would leave the row looking broken.
function MonogramMark({ harness, size }) {
  const letter = String(harness ?? '').trim().slice(0, 1).toUpperCase()
  if (!letter) return null
  return (
    <span
      className="brand-mark-box brand-mark-mono"
      style={{ width: size, height: size, fontSize: Math.max(8, Math.round(size * 0.58)) }}
      aria-hidden="true"
    >
      {letter}
    </span>
  )
}

// Renders a harness's brand mark at the given size. An id with no mark here
// (a plugin's) is a monogram tile; no id at all renders nothing.
export function HarnessMark({ harness, size = 14 }) {
  // hasOwn, not a plain lookup: a harness id is an arbitrary word, and one
  // like "constructor" would otherwise resolve to Object's own member.
  const mark = Object.hasOwn(MARKS, harness) ? MARKS[harness] : null
  if (!mark) return <MonogramMark harness={harness} size={size} />
  return (
    <span
      className="brand-mark-box"
      style={{ width: size, height: size, '--mark-scale': mark.optical }}
    >
      <mark.M />
    </span>
  )
}
