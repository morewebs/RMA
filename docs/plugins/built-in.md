# Built-in plugins

A built-in plugin ships with RMA. It is listed with the others under Skills &
Plugins > Plugins > Installed, marked **Built in**, with a switch and no
Remove. It needs no marketplace and no network, and updates with RMA. The
Focus timer is the first.

It is a feature folder of the console ([feature-views.md](../feature-views.md),
[feature-settings.md](../feature-settings.md)), not an installed package: it
runs as part of the app, with no frame, no powers to review and no
`openremote.json`. A plugin from anyone else cannot be built in.

## plugin.js

Adding this file to `src/features/<id>/` is what makes the feature a plugin.
Every field is required and an unknown one is refused.

```js
export default {
  name: 'Focus timer',      // 1 to 32 characters
  description: 'Work, then rest, on repeat, until you stop.',
  icon: 'Timer',            // a Phosphor icon name
  on: true,                 // before the person has chosen
  desktop: true,            // the desktop app only: other consoles do not list it
  kinds: ['focus'],         // notification kinds that are its own (notify/kinds.js)
  cues: ['phase'],          // sounds that are its own (sounds/cues.js)
}
```

## Plugin.jsx

Optional, for what needs code. A default export of any of:

| Part | |
|---|---|
| `Background` | A component mounted in each console window for as long as the plugin is on. |
| `Indicator` | A small button in the desktop title bar, given `onOpen`, which opens the plugin's Settings tab. It draws nothing unless something of the plugin runs, as the Focus timer's time left does. |
| `ending()` | What turning it off now would end, or null: `{ title, body, action }`. The person confirms it first. |
| `off()` | Ends it. Off is kept only after this settles; if it throws, the plugin stays on and the row says why. |

Anything the feature runs outside its own pages belongs in `Background`, and
`off()` must also stop what the shell or the daemon runs for it.

## What the switch takes with it

Its view, sidebar tile, More row, palette row and key; its Settings tabs and
their search rows; its rows in Notifications and Sounds, its indicator in
the title bar, and its cards on screen. Its stored settings stay. A plain module asks `featureOn(id)`
(`src/features/built-in.js`); a component reads `builtIns` from `usePlugins()`.

Not covered: the island has no slot for a feature, so there is nothing to turn
off there, and a daemon module of the same id keeps running unless `off()`
stops it.

The choice is kept on this computer (`openremote-built-in-plugins` in the
console's storage). Only what the person chose is stored, so a plugin nobody
touched follows `on`.
