import { N_ } from '../../i18n/index.js'
import { row } from '../settings-registry.js'

export const sections = [
  { id: 'island', label: N_('Island'), group: 'preferences', phone: false, web: false },
]

export const rows = [
  row('island-on', 'island', N_('Show the island'), N_('A small window at the top of the screen that shows which chats are working or waiting for you.'), ['overlay', 'always on top', 'top bar']),
  row('island-hover', 'island', N_('Open on hover'), N_('Resting the pointer on the compact island opens it.'), ['mouse', 'pointer']),
  row('island-fold-away', 'island', N_('Fold away after'), N_('Minutes before the compact island folds, once the pointer leaves it.'), ['minutes', 'hide']),
  row('island-auto-fold', 'island', N_('Auto-fold after'), N_('Seconds after the pointer leaves the open island, from 5 to 120.'), ['seconds', 'close']),
  row('island-folded', 'island', N_('When folded, show'), N_('The folded island stays as a small shape at the top of the screen. With Nothing, point at the very top edge to bring it back.'), ['clock', 'time', 'usage', 'hide', 'invisible']),
  row('island-clock', 'island', N_('Show the clock in the compact island'), N_('The date and time beside the chats.'), ['time', 'date']),
  row('island-display', 'island', N_('Show on'), N_('Which display the island lives on. A display that is unplugged is used again when it returns.'), ['monitor', 'screen']),
  row('island-position', 'island', N_('Position'), N_('The top centre of the display, or one of its corners.'), ['corner', 'place', 'move']),
  row('island-click', 'island', N_('Clicking a chat opens it'), N_('A click on a face in the open island also opens that chat. Shift and click opens it in its own window.'), ['open', 'pop out']),
  row('island-shortcut', 'island', N_('Shortcut to open the island'), N_('Works from any app and gives the island the keyboard. Off until you set one.'), ['keys', 'desktop wide']),
  row('island-new-shortcut', 'island', N_('Shortcut to start a new chat'), N_('Opens the island on New chat from any app. Off until you set one.'), ['keys', 'desktop wide', 'terminal']),
  row('island-outside', 'island', N_('Chats running outside RMA'), N_('Claude Code and Codex in a terminal or an editor show in the island while they work. Their history also shows in your sidebar, and stays on this device.'), ['terminal', 'claude code', 'codex', 'editor', 'history']),
  row('island-main', 'island', N_('Main App'), N_('Always in the island, and takes none of the four slots.'), ['slot', 'face']),
  row('island-usage-open', 'island', N_('App usage in the open island'), N_('A small figure in the header for each App you switch on. Press it for its limits.'), ['limits', 'quota', 'left']),
  row('island-usage-compact', 'island', N_('App usage in the compact island'), N_('A gauge with what one App has left, beside the faces.'), ['limits', 'quota', 'gauge']),
  row('island-usage-tray', 'island', N_('App usage in the tray menu'), N_('A line for each signed-in App with what it has left, while the island is on.'), ['limits', 'quota', 'tray', 'taskbar']),
  row('island-slots', 'island', N_('In the island'), N_('Up to four more Apps and Bots. Others show while they are busy.'), ['slots', 'colour', 'bots']),
]

export const blurbs = { island: N_('A small window at the top of the screen for your chats.') }

export const terms = { island: ['overlay', 'always on top'] }
