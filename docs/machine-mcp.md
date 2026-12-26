# Machine MCP

Machine MCP gives an assistant you already use a link to one of your computers. Claude, ChatGPT, Cursor or any other assistant that can add a remote MCP server can then read files, edit them and run commands there. The free Claude plan is enough. You need RMA on the computer and a free moreweb account.

One link is one computer, and any number of assistants can use it at the same time. It is off until you turn it on, on that computer.

It is not Cloud MCP. [Cloud MCP](../README.md#e2ee-by-default-opt-in-cloud-mcp) lets an assistant drive your RMA chats. Machine MCP lets it work on the computer itself.

## Set it up

1. In RMA on the computer, open **Settings > Other assistants**. Sign in if it asks.
2. Turn on **Let other assistants use this computer**. If your account only allows end-to-end encrypted connections, RMA first tells you what changes and asks.
3. Copy the link.
4. Add it to your assistant, sign in to your moreweb account when asked, and allow access.

The page has these steps for each assistant, with a button that opens the right page.

| Assistant | Where the link goes |
| :--- | :--- |
| Claude | [Customize > Connectors](https://claude.ai/customize/connectors), **+ Add**, **Add custom connector**. The free plan allows one custom connector. |
| ChatGPT | [Plugins](https://chatgpt.com/plugins), the plus button, **Add custom MCP server**, with OAuth. Your plan or workspace has to allow custom MCP servers. |
| Cursor | `.cursor/mcp.json` in your home folder, as `{"mcpServers": {"my-computer": {"url": "<link>"}}}`. |
| Claude Code | `claude mcp add --transport http --scope user my-computer <link>`, then `/mcp` to sign in. |
| Others | Wherever it adds a remote MCP server: Streamable HTTP, with OAuth. |

Then ask for something: "Open my project in Projects/calendar and fix the failing test."

## What assistants can do

You choose one of three levels, and it applies to every assistant on the link:

- **Read files**: open and search files.
- **Read and edit files**: also create and change files.
- **Everything, including commands**: also run commands. This is what you get when you first turn it on.

The start folder is where assistants begin. It is a starting point, not a fence: they can open other folders too. If the folder you chose is not there, for example because its drive is not connected, assistants are told so and nothing runs until it is back or you choose another.

## Safety, in plain words

- **There is no sandbox.** With commands allowed, an assistant can do anything your own account on the computer can do: delete files, install programs, use the accounts you are signed in to. Choose a lower level if you do not want that.
- **Reading is broad too.** At every level an assistant can read the files your account can read, and what it reads goes to the company that runs it. Only RMA's own data folder is closed to the file tools. Commands are not held back from it.
- **Assistants can be misled.** A web page or a file can contain instructions meant for the assistant. Leave its approval prompts on for commands if it has them.
- **Requests pass through moreweb.** They are encrypted on the way to moreweb and from there to your computer, but moreweb's server is in the middle and can read them while it passes them on. It does not store them. This is not end-to-end encryption.
- **It uses an account-wide setting.** Machine MCP needs Cloud features, which applies to your whole account. While it is on, moreweb's server is one of your account's devices, as [Cloud MCP](../README.md#e2ee-by-default-opt-in-cloud-mcp) explains. Your other computers stay closed to Machine MCP until you turn it on there.
- **The link alone is not enough.** Whoever uses it has to sign in to your moreweb account and allow access.

## See, stop and undo

The Other assistants page shows, while it is open:

- **Connected assistants.** Disconnect one, and the commands it started stop. It has to sign in again to come back.
- **Running commands.** Stop one, or all of them. A server that a finished command left running is listed too.
- **Recent activity.** What each assistant did and when, with the output of commands and the changes to files. It is kept on this computer, for the newest 1,000 actions.

Open an edit and choose **Undo this change** to put the file back. The limits:

- Only edits made with the file tools can be undone. What a command changed is not tracked file by file.
- Undo works while the file is still exactly as the assistant left it. If anything changed it since, RMA leaves it alone. To undo several edits to one file, start with the newest.
- RMA keeps up to 200 MB of earlier versions. Past that, the oldest can no longer be undone.

Use git for work you care about.

## Turn it off

Turn off the switch. Assistants lose access at once, and the commands they were running are stopped. The link is kept, so turning it on again works with the assistants you already set up. Signing out of your moreweb account on the computer, or removing the computer from the account, stops them too.

**New link** makes a new address and stops the old one at once. Every assistant then needs the new link.

You can also pause or delete the link on your [RMA dashboard](https://rma.sh/dashboard/#mcp), under **Cloud MCP**. Turning off Cloud features under **Security** stops every link on your account.

## When something is wrong

| What you see | What to do |
| :--- | :--- |
| The assistant says the computer is offline | Turn the computer on, wake it and open RMA. |
| The assistant asks you to sign in again | Sign in. This also happens after you disconnect it. |
| The assistant has no tool to edit files or run commands | Check the access level on the page. Some assistants only notice a change in a new chat, or after you refresh the connector. |
| "This computer cannot reach moreweb right now" | Check the internet connection. RMA keeps trying by itself. |
| "The link was paused from another device" | Choose **Resume** on the page. |
| "Your account is back to end-to-end encryption only" | Choose **Review and allow** on the page, or leave it off. |
| The assistant says the start folder is not there | Connect its drive or put the folder back, or choose another start folder on the page. |
| "Not everything could be ended" | Try again. If the command stays in the list, end it in your system's task manager. |
| A command keeps running after the assistant moved on | Stop it under **Running commands**. |

## Limits

- The computer has to be on and awake, with RMA open.
- A computer that joined your account with an enrollment code cannot set up its own link yet.
- A command that takes longer than 45 seconds carries on in the background, and the assistant checks on it. At most 16 run at once.
- Assistants see text and pictures. They cannot see your screen, or use the mouse or a browser.
- Machine MCP is set up in the desktop app, not on a phone.
