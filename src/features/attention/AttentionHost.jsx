// Draws nothing. The attention feature's wire into one main window.

import { useShortcut } from '../../keyboard.jsx'
import { toggleSounds } from '../sounds/sounds.js'

export default function AttentionHost() {
  useShortcut('mute-sounds', () => { toggleSounds() })
  return null
}
