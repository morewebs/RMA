// The locked RMA mark in its 200 x 200 box: five static arcs and three dots.
// The splash draws it, and the companion's body is made of it.

export const ARCS = [
  ['#FF5A2C', 'M117.8 26.11A76 76 0 0 1 139.66 35.17'],
  ['#FFC324', 'M164.83 60.34A76 76 0 0 1 173.89 82.2'],
  ['#4AD295', 'M173.89 117.8A76 76 0 0 1 117.8 173.89'],
  ['#42C6FF', 'M82.2 173.89A76 76 0 0 1 60.34 164.83'],
  ['#5983FC', 'M35.17 139.66A76 76 0 0 1 26.11 117.8'],
]

export const DOTS = [
  ['#C65CE0', 26.85, 79.37],
  ['#5983FC', 46.26, 46.26],
  ['#42C6FF', 79.37, 26.85],
]

export const MARK_COLORS = Object.freeze({
  orange: '#FF5A2C', yellow: '#FFC324', green: '#4AD295', cyan: '#42C6FF', blue: '#5983FC', magenta: '#C65CE0',
})

const CENTRE = 100
const angle = (x, y) => Math.atan2(y - CENTRE, x - CENTRE)

/** Each arc as [colour, start angle, end angle], clockwise in radians. */
export const ARC_SPANS = ARCS.map(([color, d]) => {
  const n = d.match(/[\d.]+/g).map(Number)
  return [color, angle(n[0], n[1]), angle(n[7], n[8])]
})

/** Each dot as [colour, angle]; all three sit on the arcs' radius. */
export const DOT_ANGLES = DOTS.map(([color, x, y]) => [color, angle(x, y)])

/** The arcs' stroke over their radius. */
export const STROKE_RATIO = 24 / 76
