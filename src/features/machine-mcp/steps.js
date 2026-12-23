// How to add the link to each assistant, checked against that assistant's own
// help pages. A step is text; `quote` marks words to look for on screen.

/** A name every client accepts: letters, digits and hyphens. */
export function serverName(computer) {
  const name = String(computer ?? '').normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase()
    .replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40).replace(/-+$/, '')
  return name || 'my-computer'
}

export function assistants(link, computer) {
  const name = serverName(computer)
  const allow = 'Sign in to your moreweb account when asked, and allow access to this computer.'
  return [
    {
      id: 'claude',
      label: 'Claude',
      steps: [
        'Choose “+ Add”, then “Add custom connector”.',
        'Give it a name, paste the link, and choose “Continue”.',
        'Keep the settings Claude finds, and choose “Add”.',
        allow,
      ],
      note: 'Works on the free Claude plan, which allows one custom connector.',
      open: { label: 'Open Claude’s connectors', url: 'https://claude.ai/customize/connectors' },
    },
    {
      id: 'chatgpt',
      label: 'ChatGPT',
      steps: [
        'Choose the plus button, then “Add custom MCP server”.',
        'Give it a name, and paste the link under “Connection”.',
        'Choose OAuth, tick “I understand and want to continue”, then “Create as a plugin”.',
        allow,
        'In a new chat, type @ and pick it.',
      ],
      note: 'Your ChatGPT plan or workspace has to allow custom MCP servers.',
      open: { label: 'Open ChatGPT’s plugins', url: 'https://chatgpt.com/plugins' },
    },
    {
      id: 'cursor',
      label: 'Cursor',
      steps: [
        'Open .cursor/mcp.json in your home folder, or create it.',
        'Add this. If the file already lists servers, add only the inner entry.',
        allow,
      ],
      code: { after: 1, label: 'Copy settings', text: JSON.stringify({ mcpServers: { [name]: { url: link } } }, null, 2) },
      open: { label: 'Open Cursor’s guide', url: 'https://cursor.com/docs/mcp' },
    },
    {
      id: 'claude-code',
      label: 'Claude Code',
      steps: [
        'Run this in a terminal on the computer where you use Claude Code.',
        'Start Claude Code, enter /mcp, and choose the new server to sign in.',
        'Allow access to this computer.',
      ],
      code: { after: 0, label: 'Copy command', text: `claude mcp add --transport http --scope user ${name} ${link}` },
      open: { label: 'Open Claude Code’s guide', url: 'https://code.claude.com/docs/en/mcp' },
    },
    {
      id: 'other',
      label: 'Other',
      steps: [
        'Find where your assistant adds a remote MCP server or a custom connector.',
        'Paste the link. If it asks, choose Streamable HTTP and OAuth.',
        allow,
      ],
      note: 'It has to support remote servers with a browser sign-in.',
    },
  ]
}
