const FACES = [
  { id: '01', name: 'Scout', light: '#cabaff', dark: '#8472cb', shape: 'M13 24C15 12 29 9 42 10c17 1 27 10 28 24l-1 13c-1 15-12 21-30 21-17 0-28-5-30-19-2-10 1-19 4-25Z', eyes: 'M30 38v5m14-2 4-3 4 3' },
  { id: '02', name: 'Relay', light: '#9ee3dc', dark: '#519a9e', shape: 'M25 10c7-3 25-3 32 0l6 10c8 2 12 8 12 17 0 10-6 16-13 17L53 68H28L17 56C7 54 4 48 4 40c0-9 4-16 13-18Z', eyes: 'M27 41h6m13 0h6' },
  { id: '03', name: 'Beacon', light: '#ffc49a', dark: '#c98163', shape: 'M40 8c11 0 15 9 22 16 7 7 12 11 12 22 0 14-13 22-34 22S6 60 6 46c0-11 6-15 13-22C26 17 30 8 40 8Z', eyes: 'M29 40v1m14 0c2 4 6 4 9 0' },
  { id: '04', name: 'Tinker', light: '#f4afcc', dark: '#b96d9c', shape: 'M14 15c10-7 19-3 26 1 8-4 20-8 28-1 9 8 6 17 3 23 5 9 3 18-4 23-6 5-13 5-21 5H33C16 66 6 59 6 48c0-5 1-8 3-12-4-8-3-15 5-21Z', eyes: 'M25 41l5-4 5 4m11 0 5-4 5 4' },
  { id: '05', name: 'Orbit', light: '#a9d3ff', dark: '#618fc7', shape: 'M55 9c15 3 19 15 17 29-2 17-8 25-21 29-12 4-23 2-32-4C6 55 5 44 9 31 13 17 21 11 34 9c6-1 14-2 21 0Z', eyes: 'M29 37v7m21-7v3' },
  { id: '06', name: 'Sprout', light: '#c5dfa0', dark: '#8aa95e', shape: 'M15 23c2-9 5-14 10-14 5 0 9 7 13 10 6-3 11-10 17-9 5 1 7 6 8 13 8 6 11 14 10 25-2 14-12 21-32 21S8 61 7 47c-1-10 1-18 8-24Z', eyes: 'M27 40v2m22-2v2m-13 4q4 4 8 0' },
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

export const BOT_FACES = FACES
export const faceAvatar = (id) => `@${id}`

export function botFace(id = '', avatar) {
  const chosen = FACES.find((face) => faceAvatar(face.id) === avatar)
  if (chosen) return chosen
  const template = TEMPLATE_FACES[id.replace(/-\d+$/, '')]
  if (template) return FACES.find((face) => face.id === template)
  // Keep existing faces steady across sessions without migrating saved bots.
  let hash = 0
  for (const char of id) hash = ((hash * 31) + char.codePointAt(0)) >>> 0
  return FACES[hash % FACES.length]
}

export function isFaceAvatar(avatar) {
  return FACES.some((face) => faceAvatar(face.id) === avatar)
}
