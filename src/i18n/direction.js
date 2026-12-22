// What reading direction means outside the stylesheets: keys that move along a
// row, and distances measured from the start edge.

import { direction } from './index.js'

// 1 when the start edge is on the left, -1 when it is on the right. Multiply a
// horizontal pixel distance by it to measure from the start edge.
export const dirSign = (dir = direction()) => (dir === 'rtl' ? -1 : 1)

// The arrow key as a left-to-right layout would mean it.
export function mirrorArrow(key, dir = direction()) {
  if (dir !== 'rtl') return key
  if (key === 'ArrowLeft') return 'ArrowRight'
  return key === 'ArrowRight' ? 'ArrowLeft' : key
}

// Which way an arrow key moves along the reading direction: 'next' (also opens
// a submenu), 'prev' (also closes one), or null for any other key.
export function inlineArrow(key, dir = direction()) {
  const mirrored = mirrorArrow(key, dir)
  if (mirrored === 'ArrowRight') return 'next'
  return mirrored === 'ArrowLeft' ? 'prev' : null
}
