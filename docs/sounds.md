# Sound cues

One player for every sound the console makes. The cues are synthesised in
`src/features/sounds/synth.js`; no recording ships. Settings > Notifications
holds the master switch and a switch for each kind it lists, then the volume
and, under Each sound, a file of the person's own for each cue and the switches
of the cues that have no kind, such as the island's.

## Playing a cue

```js
import { fadeOutCue, playCue } from './features/sounds/sounds.js'

playCue('approval')               // resolves true when a voice started
fadeOutCue('companion-greeting', 0.25)
```

`playCue` stays silent, and resolves false, when sounds are off, the volume is
zero, the cue's switch is off, the name is unknown, audio is not allowed yet,
or on a phone. Callers check none of that themselves.

For something that happens in a chat, ask `cueForEvent(event, { looking })`
in `cues.js`, which holds the event table and keeps a finish or a failure
quiet while the person is looking at that chat. Requests are never quietened
by that. A request that moves to the front of the line plays its cue again.
Silent updates (steps, badges) play nothing. Quiet hours, pause, and playing a
cue in only one window belong to the caller.

## The preference

`soundStore` (from `sounds.js`): `read()` gives `{ on, volume, cues }`,
`write({ on, volume })`, `setCue(name, on)`, `subscribe(fn)`. Volume is a gain
from 0 to 0.2, 0.12 by default; `percentFromVolume` and `volumeFromPercent`
(`store.js`) map it to a 0 to 100 slider. `toggleSounds()` flips the master
switch, as a mute shortcut does, and plays `unmuted` when turning sound on.

## Cues

Names and groups are in `cues.js`. Only `listed` cues have a row in Settings,
and only cues something plays are listed: the four chat ones, the Focus timer's
`phase`, `unmuted`, and the island's own (`peek`, `open`, `close`, `blip`,
`tick`, `chime`, `send`). A feature that starts playing more sets `listed` on
them. This switch is the only one a sound has: Notifications decides where a
thing shows, not whether it rings.
`CUE_ALIASES` accepts other words (`work`, `finish`, `error`, `rma_request`).

A new cue is a row in `CUES` and a recipe in `RECIPES`. A player that needs a
file (a phone's notification channel) gets one from `cueWav(name)`.

## How they play

Cues overlap, up to three copies of one. The audio context is suspended 1.5 s
after the last cue ends. Audio is unlocked by the first click or key
(`installSoundUnlock`), and a cue held back by the browser's autoplay rule is
dropped, not played later.

## Your own sounds

`chooseCueFile(name, file)` keeps a file for one cue and answers `kept`, or why
it was refused: `large` (over 8 MB), `long` (over 30 seconds), `unplayable`,
`unreadable` or `unsaved`. It is decoded before it is kept, so a file this
webview cannot play never replaces a cue. `resetCueFile(name)` goes back to
RMA's own. The bytes live in IndexedDB (`files.js`) and the file's name in the
preference (`soundStore.read().files`), so every window of this console, the
island too, plays it from the next cue on. Nothing is synced or uploaded.
