// The quick settings card's few facts. Pure.

import { t } from '../../i18n/index.js'

export const FOLD_CHOICES = [10, 15, 30]
// Not read, not used or still connecting: nothing is wrong.
const QUIET_CLOUD = [null, undefined, 'signed-out', 'connecting']

export function quickModel({ autoFoldSeconds, sound, connected, cloud }) {
  return {
    // A delay set elsewhere, such as 20 s, checks none of the three.
    selected: FOLD_CHOICES.includes(autoFoldSeconds) ? autoFoldSeconds : null,
    dim: !sound.on,
    badges: [
      { id: 'machine', label: t('This Machine'), tone: connected === null ? 'muted' : connected ? 'green' : 'red' },
      { id: 'cloud', label: t('Cloud'), tone: cloud === 'online' ? 'green' : QUIET_CLOUD.includes(cloud) ? 'muted' : 'red' },
    ],
  }
}
