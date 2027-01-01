# Notifications

One path for everything the console tells a person: `notify(kind, payload)`.
It decides quiet hours, pause and "already looking" once, then fans out to the
cards in the corner, the sound cue and whichever channels are registered.
Settings > Notifications is a grid: what happened against card, desktop and
sound, then the volume, each sound and the quiet hours (no sounds and no hours
on a phone, which plays no console cues).

## Sending

```js
import { notify, settle } from './features/notify/notify.js'

notify('service', { key: 'ci:123', title: 'CI failed', body: 'owner/repo#12', tone: 'failure', sticky: true })
settle('ci:123') // answered or gone: take back the card and tell the channels
```

It answers `{ delivered, reason, id, cue }`; `reason` is `unknown`,
`duplicate` or `looking`.

Kinds (`kinds.js`): `approval`, `question` and `app_access` (requests), `finished`,
`failed`, `limited`, `bot_done`, `service`, `update`, `whats-new`, `focus`,
`recap`. A feature that starts sending one sets `listed` on it, which adds its
switches to Settings.

| Payload field | Meaning |
|---|---|
| `key` | Identity of the event. A key already heard is dropped, so it must be new for each occurrence. |
| `chatId`, `harness` | The chat it is about: used by "already looking", the App name and the card's Open chat. |
| `title`, `body` (or `line`) | Words on the card, already through `t()`. Never a command, a path or file content. |
| `actions` | `[{ label, run }]` buttons on the card. |
| `render` | A component `({ toast, dismiss })` that draws the whole card. |
| `sticky`, `duration` | Requests stay until settled; other cards leave after 8 s. The console's own requests leave after 10 s where a title bar keeps their count. |
| `tone` | `service` only: `failure`, `review` or `success`. |
| `cue` | A cue name instead of the kind's own, or null. |
| `sound`, `toast` | `false` to leave that out. |
| `quiet` | Names to skip: `toast`, `sound`, `os`, `island`, `push`. |
| `quietWhenLooking` | `false` to tell even when the chat is on screen. |
| `looking` | `true` when the sender already found the person looking, for an answer it had to wait for. |
| `phase` | `focus` only: `work` or `rest`. |
| `practice` | Never pushed. |

## What is decided

- **Already looking:** the chat is on screen in the focused window, main or
  pop-out. A finish, failure or Bot result then does nothing. A request still
  sounds, and reaches the island, but gets no card and no system notification.
  A focused window refreshes its record every 5 s, and a record older than
  15 s is ignored, so a window that closed cannot keep a chat quiet.
- **On screen:** a chat shown in any window that is not hidden, in a pane, in
  Bots or in a window of its own, focused or not, gets no card, and a card
  about it leaves as soon as it is shown. The sound and the system
  notification still follow "already looking".
- **Quiet hours** (off by default, 22:00 to 08:00, half hour steps, may cross
  midnight): only requests sound and reach the island. Cards still arrive, and
  the system notification channel is asked to be silent.
- **Hold** (pause): no sound and no island. Cards still arrive.
- **One noise per event:** windows of one browser profile claim a key before
  playing it. A window whose audio is still locked claims nothing.
- **One noise per burst:** the same cue rings once in 400 ms, however many
  chats ended together.

## Hooks

| Call | For |
|---|---|
| `registerChannel('os' \| 'island' \| 'push', { deliver(said), retract?(key) })` | A surface. `os` is registered by the desktop's main window (`system.js`); `island` and `push` are not registered yet. `os` is only asked while the window is not focused. `push` is off by default. |
| `registerLooking(fn(kind, payload))` | Another way of already looking, such as a watched session's own terminal in front. |
| `registerHold(fn(kind, payload))` | Pause. |
| `onNotify(fn(said))` | Hear everything, including what was too quiet to show. |
| `isLooking(kind, payload)`, `isQuietHours()` | The same decisions for surfaces that draw their own state. |
| `notifyStore` | `read()` gives `{ cards, system, kinds, quiet }`. |

`said` is `{ kind, key, payload, heading, title, body, urgent, silent, quietHours,
looking, focused }`.

## What the console sends on its own

`NotifyWatcher` reads the chat list in each main window: a new approval or
question (`key` is `request:<decision id>`, settled when it leaves), a turn
that finished, a failure, and `limited`: an App's plan limit stopped a chat (in
place of its failure), or that limit has reset (once for all the chats it
stopped, and not for one that goes on by itself). A turn's end waits 0.6 s, so
that a limit right behind it takes its place. While a chat works, the limits of its
computer are read every five minutes, and one that falls below 10% is told once
(`low-limits.js`). A chat's live stream counts only once it has
caught up with the list, so a transcript replaying old turns says nothing.
Nothing from the first list after connecting,
nothing older than ten minutes, no finishes from workers (their lead reports),
none for a turn the person stopped. Push to phones and the web stays the
daemon's own and is separate from the `push` channel here.

The Focus timer says when it moves from work to rest and back (`focus`) from its
own `Plugin.jsx`, while that built-in plugin is on
([built-in.md](plugins/built-in.md)).

## What still waits

A card is news and leaves. A request stays at the top of the sidebar's chat
list under "Needs you", even if its project or App is folded. The title bar
counts requests outside the open chats when their rows are out of sight
(`NeedsYouMark.jsx`). Pressing the count opens the chat that
has waited longest. In Bots on a phone there is no title bar, so there the card
stays until it is answered or closed.

## Desktop notifications

`system.js` hands what the bus says to the shell (`system_notify.rs`), only
while no RMA window has the focus. They are silent, as RMA's own sound has
already played, and one that is answered is taken back. On Windows pressing one
brings RMA forward on the chat; on a Mac and Linux it only tells. In privacy
mode the App's name stands in for the chat's title.

On Android the same channel goes to `phone/Notices.kt`, and pressing one opens
its chat. While a chat that was opened on the phone works and RMA is not in
front, `phone/WorkService.kt` keeps RMA connected and shows one notification
with the chat's step and its time (`src/phone/live-work.js`). It ends when the
chat does, when the person comes back or closes it, and after Android's six
hours a day. Without a chat at work nothing runs, so news then waits until RMA
is opened. With the app lock on, a notification names no chat.

## The stack

`src/toasts.js` is the queue (four on screen, twenty waiting, requests first),
`src/Toasts.jsx` draws it. Switching cards off removes the bus's cards only,
not a note a feature pushed into the queue itself. `src/toast-place.js` says
where the stack goes: on the end of the sidebar's list, or above the message box
when no sidebar is open, never over a page's title or its main button. A plugin's `ui.toast` goes into the same stack, at
most three at once, and is not affected by the card switches. The stack is
drawn by `PluginProvider`, so every console window has it.
