// The looks RMA ships, in the order the grid offers them. Each is a look file
// like anyone's own; its name is also listed here so it can be translated.

import { N_ } from '../../../i18n/index.js'
import newYearHat from './new-year-hat.json' with { type: 'json' }
import winterHat from './winter-hat.json' with { type: 'json' }
import pointedHat from './pointed-hat.json' with { type: 'json' }
import rabbitEars from './rabbit-ears.json' with { type: 'json' }
import shades from './shades.json' with { type: 'json' }
import headset from './headset.json' with { type: 'json' }
import hardHat from './hard-hat.json' with { type: 'json' }
import beanie from './beanie.json' with { type: 'json' }
import roundGlasses from './round-glasses.json' with { type: 'json' }
import visor from './visor.json' with { type: 'json' }
import headlamp from './headlamp.json' with { type: 'json' }
import scarf from './scarf.json' with { type: 'json' }
import bowTie from './bow-tie.json' with { type: 'json' }
import bucketHat from './bucket-hat.json' with { type: 'json' }
import cap from './cap.json' with { type: 'json' }
import flower from './flower.json' with { type: 'json' }
import antenna from './antenna.json' with { type: 'json' }
import arcHalo from './arc-halo.json' with { type: 'json' }
import monocle from './monocle.json' with { type: 'json' }
import nightMode from './night-mode.json' with { type: 'json' }

export const BUILTIN_FILES = [
  newYearHat, winterHat, pointedHat, rabbitEars, shades, headset, hardHat, beanie, roundGlasses, visor, headlamp, scarf, bowTie, bucketHat, cap, flower, antenna, arcHalo, monocle, nightMode,
]

export const BUILTIN_NAMES = Object.freeze({
  'new-year-hat': N_('New Year hat'),
  'winter-hat': N_('Winter hat'),
  'pointed-hat': N_('Pointed hat'),
  'rabbit-ears': N_('Rabbit ears'),
  'shades': N_('Shades'),
  'headset': N_('Headset'),
  'hard-hat': N_('Hard hat'),
  'beanie': N_('Beanie'),
  'round-glasses': N_('Round glasses'),
  'visor': N_('Visor'),
  'headlamp': N_('Headlamp'),
  'scarf': N_('Scarf'),
  'bow-tie': N_('Bow tie'),
  'bucket-hat': N_('Bucket hat'),
  'cap': N_('Cap'),
  'flower': N_('Flower'),
  'antenna': N_('Antenna'),
  'arc-halo': N_('Arc halo'),
  'monocle': N_('Monocle'),
  'night-mode': N_('Night mode'),
})
