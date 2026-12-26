import { row } from '../settings-registry.js'

export const sections = [
  { id: 'machine-mcp', label: 'Other assistants', group: 'machine-mcp', phone: false, web: false },
]

// Only what the page draws whether it is on or off, so a search result always
// lands on a row. The rest is found through these rows' terms.
export const rows = [
  row('machine-mcp-on', 'machine-mcp', 'Let other assistants use this computer', 'One link for Claude, ChatGPT, Cursor and other assistants.', [
    'machine mcp', 'connector', 'remote mcp', 'mcp link', 'claude.ai', 'chatgpt', 'cursor', 'start folder', 'run commands',
    'edit files', 'connected agents', 'disconnect', 'new link', 'remote access',
  ]),
  row('machine-mcp-activity', 'machine-mcp', 'Recent activity', 'What assistants did here, with changes you can undo.', [
    'undo', 'diff', 'history', 'audit', 'log',
  ]),
]

export const blurbs = {
  'machine-mcp': 'Let an assistant you already use, like Claude’s free chat, read files, edit them and run commands on this computer. You copy one link; nothing else to install.',
}
