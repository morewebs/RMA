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
//   muse       Meta's loop, which Muse Code wears - simple-icons' official path
//   freehand   Microsoft Freehand's mark - src/freehand/web/favicon.svg verbatim
//
// Other plugin Apps bring their own mark (harness-icons.js).

import { useId, useState } from 'react'
import { siClaudecode, siMeta, siOpencode } from 'simple-icons'
import codexUrl from './assets/codex.png'
import { ACP_MARKS } from './acp-marks.jsx'
import { useHarnessIcon } from './harness-icons.js'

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

export function CodexMark() {
  return <img alt="Codex" src={codexUrl} className="brand-mark" draggable={false} />
}

export function GrokMark() {
  // xAI renders its mark black-on-light or white-on-dark.
  return (
    <Mark viewBox="0 0 466.04 516.93" color="var(--mono-mark, #FFFFFF)" title="Grok Build">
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
  // Use OpenCode's monochrome mark in both appearances.
  return (
    <Mark viewBox="0 0 24 24" color="var(--mono-mark, #FFFFFF)" title="OpenCode">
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

export function MuseMark() {
  // #0467DF - Meta's official blue.
  return (
    <Mark viewBox="0 0 24 24" color="#0467DF" title="Muse Code">
      <path fill="var(--mark)" d={siMeta.path} />
    </Mark>
  )
}

const FREEHAND_GRADIENTS = [
  ['b0', -88, 392, 285, '#FFC42E'],
  ['b1', 256, 195, 273, '#FF8A2A'],
  ['b2', 626, 307, 273, '#22C3F3'],
  ['b3', 209, 405, 273, '#3A78FF'],
  ['b4', 411, -80, 285, '#FF8A2A'],
  ['b5', 299, -176, 322, '#FF4A4A'],
  ['b6', 194, 20, 285, '#FF4D8D'],
  ['b7', 129, 600, 298, '#7A4DFF'],
  ['b8', -1, 680, 322, '#3A78FF'],
]

const FREEHAND_PATH =
  'M144.48 320.96Q138.94 322.57 133.89 319.79Q128.85 317.01 127.24 311.48Q125.63 305.94 128.41 300.89Q131.19 295.84 136.72 294.25Q159.71 287.53 185.64 270.45Q193.69 265.15 201.54 259.19Q202.69 239.12 203.73 215.12Q203.87 211.9 203.94 210.29Q204.02 208.67 204.15 205.64Q205.41 177 206.27 162.67Q206.36 161.16 206.53 158.1Q207.97 132.97 211.33 121.05Q217.83 97.98 233.78 85.52Q248.19 74.3 266.21 74.92Q284.55 75.54 297.68 88.19Q307.99 98.12 312.94 114.07Q323.08 146.85 302.17 186.96Q285.01 219.9 253.16 251.2Q252.34 267.19 251.62 278.19Q251.18 284.9 250.69 291.29Q261.23 287.11 272.76 283.31Q316.55 268.9 369.51 261.57Q375.21 260.79 379.8 264.26Q384.39 267.74 385.18 273.45Q385.96 279.15 382.49 283.74Q379.01 288.34 373.31 289.13Q331.28 294.93 295.25 305.5Q269.05 313.18 247.8 322.83Q245.44 344.39 242.41 360.93Q237.72 386.4 232.21 399.96Q225.47 416.56 213.48 426.29Q199.06 438.02 181.68 437.02Q169.08 436.29 160.13 428.85Q146.49 417.55 147.18 396.58Q147.71 380.35 156.11 363.72Q165.44 345.27 184.68 329.02Q190.46 324.14 196.98 319.54Q198.11 308.69 199.17 295.02Q171.29 313.13 144.48 320.96ZM255.2 207.55Q259.84 201.82 264 196.04Q282.02 170.92 287.03 149.53Q289.15 140.49 288.54 133.02Q287.83 124.41 284.23 116.74Q282.29 112.57 279.74 109.78Q273.78 103.23 269.15 107.19Q263.56 111.97 260.02 128.95Q258.63 135.62 257.91 149.5Q257.85 150.7 257.81 151.29L257.28 161.8L256.66 174.53Q256.17 184.94 255.28 205.78Q255.24 206.7 255.2 207.55ZM191.14 361.36Q182.08 371.78 178.06 383.03Q175.58 389.98 175.08 395.73Q174.75 399.54 175.44 402.8Q176.02 405.52 176.84 406.12Q177.11 405.94 177.5 405.54Q179.18 403.84 181.07 399.86Q183.65 394.4 185.78 386.6Q188.27 377.54 191.14 361.36Z'

export function FreehandMark() {
  const uid = useId()
  return (
    <Mark viewBox="0 0 512 512" color="#D43DD0" title="Freehand">
      <defs>
        {FREEHAND_GRADIENTS.map(([suffix, cx, cy, r, stop]) => (
          <radialGradient
            key={suffix}
            id={`${uid}-${suffix}`}
            gradientUnits="userSpaceOnUse"
            cx={cx}
            cy={cy}
            r={r}
          >
            <stop offset="0" stopColor={stop} stopOpacity="1" />
            <stop offset="1" stopColor={stop} stopOpacity="0" />
          </radialGradient>
        ))}
      </defs>
      <rect width="512" height="512" rx="115.2" fill="#D43DD0" />
      {FREEHAND_GRADIENTS.map(([suffix]) => (
        <rect key={suffix} width="512" height="512" rx="115.2" fill={`url(#${uid}-${suffix})`} />
      ))}
      <path fill="#FFFFFF" d={FREEHAND_PATH} />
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
  muse: { M: MuseMark, optical: 1.1 },
  freehand: { M: FreehandMark, optical: 1.0 },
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

// Renders a harness's mark at the given size: the icon a plugin App brought
// (never one of the built-in Apps'), else the mark bundled here, else a
// monogram tile. No id at all renders nothing.
export function HarnessMark({ harness, size = 14 }) {
  const own = useHarnessIcon(harness)
  const [failed, setFailed] = useState(null)
  if (own && own !== failed) {
    return (
      <span className="brand-mark-box" style={{ width: size, height: size }}>
        <img className="brand-mark" src={own} alt="" draggable={false} onError={() => setFailed(own)} />
      </span>
    )
  }
  // hasOwn, not a plain lookup: a harness id is an arbitrary word, and one
  // like "constructor" would otherwise resolve to Object's own member.
  const mark = Object.hasOwn(MARKS, harness) ? MARKS[harness] : null
  if (Object.hasOwn(ACP_MARKS, harness)) {
    return <span className="brand-mark-box" style={{ width: size, height: size }}>{ACP_MARKS[harness]}</span>
  }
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
