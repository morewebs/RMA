// Where an address sends what is typed, under its field. The slot is always
// there, so the line appearing or changing moves nothing below it.

import { exposureLine } from './form-checks.js'
import './exposure-hint.css'

export default function ExposureHint({ url, hasKey = false, emptyIsLocal = false, quiet = false }) {
  const line = quiet ? null : exposureLine(url, { hasKey, emptyIsLocal })
  return (
    <span className="exposure-hint" role="status" data-tone={line?.tone}>
      {line?.text}
    </span>
  )
}
