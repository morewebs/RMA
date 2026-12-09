import { memo } from 'react'
import { qrRows } from './qr.js'

const QUIET_ZONE = 4

/** Crisp monochrome QR code rendered as a single SVG path on a white quiet zone. */
const GuestQrCode = memo(function GuestQrCode({ url, decorative = false }) {
  let rows
  try {
    rows = qrRows(url)
  } catch {
    return (
      <div className="pair-qr-fallback">
        Could not draw the QR code. Use the pairing link instead.
      </div>
    )
  }
  const side = rows.length + QUIET_ZONE * 2
  const path = rows
    .flatMap((row, y) => row.flatMap((on, x) => (on ? [`M${x + QUIET_ZONE},${y + QUIET_ZONE}h1v1h-1z`] : [])))
    .join('')

  return (
    <svg
      className={decorative ? 'pair-qr-svg pair-qr-svg--blurred' : 'pair-qr-svg'}
      viewBox={`0 0 ${side} ${side}`}
      role={decorative ? undefined : 'img'}
      aria-label={decorative ? undefined : 'Guest pairing QR code'}
      aria-hidden={decorative || undefined}
    >
      <rect width={side} height={side} fill="#fff" />
      <path d={path} fill="#111" shapeRendering="crispEdges" />
    </svg>
  )
})

export default GuestQrCode
