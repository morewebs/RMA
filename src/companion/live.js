// The one companion world of this console: its emote hub and its cues.

import { playCue } from '../features/sounds/sounds.js'
import { createEmoteHub } from './emotes.js'

export const companionCue = (name) => { playCue(name) }

export const companionHub = createEmoteHub({ cue: companionCue })

/** The call other parts of the console make when something happens. */
export const companionEmote = (event) => companionHub.emote(event)
