const FACES = [
  { id: '01', name: 'Scout', color: '#ff9d00', shape: 'M16 1 29 9 29 23 16 31 3 23 3 9Z' },
  { id: '02', name: 'Relay', color: '#00ae99', shape: 'M16 5A8 8 0 0 1 27 16A8 8 0 0 1 16 27A8 8 0 0 1 5 16A8 8 0 0 1 16 5Z' },
  { id: '03', name: 'Beacon', color: '#ff384d', shape: 'M9 6Q17 1 25 6Q32 12 30 21Q24 30 7 27Q0 22 2 14Z' },
  { id: '04', name: 'Tinker', color: '#f02b85', shape: 'M4 10 12 3 24 4 31 16 28 26 12 30 1 24Z' },
  { id: '05', name: 'Orbit', color: '#3685f5', shape: 'M16 1Q29 13 29 20A13 11 0 0 1 3 20Q3 14 16 1Z' },
  { id: '06', name: 'Sprout', color: '#a674f2', shape: 'M2 14Q3 2 16 2T30 14V22Q30 29 22 29H10Q2 29 2 21Z' },
]

const TEMPLATE_FACES = {
  'pr-reviewer': '01',
  'ci-flake-investigator': '02',
  'morning-repo-digest': '03',
  'issue-triager': '04',
  'dependency-bumper': '06',
  'docs-syncer': '05',
  'security-scanner': '05',
  'release-notes-drafter': '03',
  'test-coverage-scout': '01',
  'flaky-test-quarantine': '02',
  'accessibility-reviewer': '04',
  'stale-pr-nudger': '06',
}

// The colours a face can wear: each face's own, and two more.
const COLOURS = [
  ...FACES.map(({ id, color }, at) => ({ id, color, name: ['Amber', 'Teal', 'Red', 'Pink', 'Blue', 'Violet'][at] })),
  { id: '07', name: 'Lime', color: '#8fc93a' },
  { id: '08', name: 'Silver', color: '#b9c0cc' },
]

export const BOT_FACES = FACES
export const FACE_COLOURS = COLOURS
/// A face as a bot keeps it: `@01` in its own colour, `@01:05` in another.
export const faceAvatar = (id, colour = id) => (colour === id ? `@${id}` : `@${id}:${colour}`)

const drawn = new Map()

function pickedFace(avatar) {
  const [, id, colour = id] = /^@(\d\d)(?::(\d\d))?$/.exec(avatar ?? '') ?? []
  const face = FACES.find((each) => each.id === id)
  const paint = COLOURS.find((each) => each.id === colour)
  if (!face || !paint) return null
  if (paint.id === face.id) return face
  // One object per face, so a list that compares them does not see a change.
  if (!drawn.has(avatar)) drawn.set(avatar, { ...face, color: paint.color, colour: paint.id })
  return drawn.get(avatar)
}

/// The colour a face wears, as its id.
export const faceColour = (face) => face.colour ?? face.id

export function botFace(id = '', avatar) {
  const chosen = pickedFace(avatar)
  if (chosen) return chosen
  const template = TEMPLATE_FACES[id.replace(/-\d+$/, '')]
  if (template) return FACES.find((face) => face.id === template)
  // Keep existing faces steady across sessions without migrating saved bots.
  let hash = 0
  for (const char of id) hash = ((hash * 31) + char.codePointAt(0)) >>> 0
  return FACES[hash % FACES.length]
}

export function isFaceAvatar(avatar) {
  return pickedFace(avatar) !== null
}
