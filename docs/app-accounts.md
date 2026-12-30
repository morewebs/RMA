# App accounts

RMA can run one App on several accounts: a work and a personal plan side by
side, or another plan when one runs out. This page says how that works, what
each App does, and where the limits are.

**What has been tried.** Only Codex accounts have been used with real sign-ins.
For every other App, sign-in and chats on an added account are tested with
made-up logins and stand-in programs, and what the App itself does is taken from
its documentation, its source or its own program. No added account of those Apps
has been signed in for real yet. Please [open an issue](https://github.com/morewebs/RMA/issues)
if one of them behaves differently.

## For users

**Add one.** Open the App under Settings > Apps. **Runs on** lists its accounts
and servers. Choose **Add** there, pick an account and sign in. RMA names it, for
example "Codex 2", and you can type another name on its row right away or later.
The names are yours: RMA does not show the address an account belongs to. Two
accounts of one App can't have the same name. If you cancel the first sign-in,
the account is taken away again.

**From another device.** You can also add an account to an App on another of your
computers. The sign-in pages of Pi, OpenCode and Freehand end on an address that
only the App's own computer can open, so the browser shows an error. Copy that
address and paste it into RMA, which hands it to the App. RMA takes only the
address the App is waiting for. A Muse Code API key can be pasted only in RMA on
the computer that runs Muse Code. From another device, use its page and code.

**Pick one.** A new chat, an App switch, a bot and an automation can each name an
account. **Main account** is the login the App already has on the computer.
It stays first, and an added account never changes it, except where the table
below says so. An automation or preset made from a chat takes the chat's account
along on the computer that holds it, and says so when it can't.

What you can count on:

- **A chat stays on its account.** If that account is signed out, deleted or can't
  be checked, the chat stops and says why. It never goes on with your existing
  sign-in, a key on the computer or another account. A chat can't be moved to
  another account of the same App.
- **A choice stays a choice.** If the account that you last used, or that a setup,
  bot or automation names, can't be used where it would run, RMA says so and asks
  you to choose. It doesn't take the main account for you.
- **A worker follows its lead.** When the agent of a chat on an account starts a
  worker on the same App, the worker is on that account too. A worker on another
  App uses that App's main account.
- **Your setup comes along** where the App allows it: settings, skills,
  instructions and MCP servers. Logins never do, and neither do settings that
  would send the App to another service or use another key. The sign-ins of your
  MCP servers stay behind too, so a server may ask again. Cursor and Kilo Code
  share those with the main account. A change you make in your own setup
  reaches the account at the next chat start. What the App changed in the account
  itself stays.
- **Sign in again** signs the same account in again. When the App can say who signed
  in and it is somebody else, RMA refuses. When it can't, for the App or for
  this one account, the console says so before you start. An App that signs in to the account's own folder changes the
  login under its chats, so they stop first. Continue them when you are done.
- **Disconnect** signs the account out and stops the chats that run on it. They
  stay readable.
- **Delete** does the same, takes the account off the list and removes the copy of
  your setup that came along. Its chats stay too.
- **An App that is gone** or too old keeps its accounts listed under Settings >
  Apps, where you can still disconnect and delete them. For an App that came with
  a plugin, install the plugin again first.
- **Models and limits** are the account's own where the App can report them, also
  from another of your devices. Elsewhere, and on a machine with an older RMA, the
  model picker says that its list comes from the main account. RMA then sends
  no model unless you pick one, so the App uses its default. Where there are no
  limits to show, the console says so.

Accounts live on the computer they were added on. A chat you start from another
of your devices can use the accounts of the machine it runs on. If that machine
has an RMA from before App accounts, RMA asks you to update it there. ChatGPT
plan accounts are seen and used on their own computer only. A phone paired by QR
code can't choose accounts.

## What each App does

| App | How you sign in | What keeps an account apart | On reconnect | Models | Limits |
|---|---|---|---|---|---|
| **Codex** | A code on OpenAI's page, the browser, or a ChatGPT plan | `CODEX_HOME` | Checked | Own list | Shown |
| **Claude Code** | A page, and the code it shows | `CLAUDE_CONFIG_DIR`, `ANTHROPIC_CONFIG_DIR` | Checked: account and organization | The App's own | Shown |
| **Grok Build** | A page Grok opens itself | `GROK_HOME` | Checked: person or team | Own list | Shown |
| **Pi Agent** | ChatGPT, in the browser. You may have to paste the address you land on | `PI_CODING_AGENT_DIR` | Checked | Own list | Not shown |
| **OpenCode** | ChatGPT, on a page. From another device you paste the address you land on | `OPENCODE_DB`, `OPENCODE_CONFIG_DIR` | Checked if OpenCode names an organization, or an email, which it does from 2.4.3 | Own list | Not shown |
| **Freehand** | ChatGPT, on a page. From another device you paste the address you land on | `FREEHAND_HOME` | Checked | The App's own | Not shown |
| **Hermes** | Nous Portal, on a page | `HERMES_HOME` | Can't be checked | The App's own | Not shown |
| **GitHub Copilot** | A GitHub token you paste | `COPILOT_GITHUB_TOKEN`, `COPILOT_HOME` | Checked: GitHub user | The App's own | Not shown |
| **Cursor Agent** | An API key you paste | `CURSOR_API_KEY`, `CURSOR_CONFIG_DIR` | Can't be checked | The App's own | Not shown |
| **Kilo Code** | An API key you paste, and an organization ID if you use one | `KILO_API_KEY`, `KILO_DB`, a provider of RMA's own | Can't be checked | Own list | Not shown |
| **Antigravity** | A Google page, and the code it shows | `--gemini_dir` | Checked if Antigravity names an email | The App's own | Not shown |
| **Muse Code** | A code on Meta's page, or an API key you paste on that computer | `XDG_CONFIG_HOME` | Checked if the login names an email, which a key does not | Own list | Shown |
| **Freebuff** (plugin) | A page | `FREEBUFF_CONFIG_DIR` | Checked | The App's own | Not shown |
| **Other plugin Apps** | What the plugin's driver offers | The variable its manifest names | What the plugin reports | The App's own | Not shown |

An App that is not in this table has its own sign-in only.

### Worth knowing

- **Codex.** A ChatGPT plan account runs with Codex's tools and Fast mode, through a
  gateway on this computer that keeps the plan's token away from Codex. Codex
  has to support device sign-in, or RMA asks you to update it.
- **Claude Code** needs 2.1.326 or later. It signs in and out by itself. RMA
  passes on its prompts, asks it who is signed in, and never opens, copies or
  stores its login, which is in `.credentials.json` in the account's folder or in
  the macOS Keychain. Its limits come from Claude Code too, which is asked for them
  without a model turn. Whether Anthropic's terms allow several accounts for your use is for you
  to check. Your Claude Code plugins don't come along. An organization's managed
  settings go before the account's, so RMA can't replace a key set there.
- **Grok Build.** Two people signed in to the same Grok team count as one
  account, because the login names the team only. A project's own
  `.grok/config.toml` can't name a key or an address: Grok reads only MCP
  servers, plugins and permissions from it.
- **Pi Agent** needs 0.99.0 or later. An account uses ChatGPT only. Your other
  providers and their keys stay with the main account.
- **Pi and Codex** both wait for their browser sign-in on port 1455, so finish one
  before you start the other.
- **OpenCode** needs 2.0.20 or later. An account uses the `openai` provider only,
  at OpenAI's own address, and runs OpenAI models only. Your settings come along
  without your providers, their keys and addresses, and models of other providers.
  A file that you named in `OPENCODE_CONFIG` stays behind. A project's own
  `opencode.json` is still read. If it gives the `openai` provider another
  address, key or header, RMA refuses to run an account there and names the file.
  An organization's managed settings go before the account's, so RMA can't replace
  an address set there.
- **Freehand** inside WSL gets a copy of your setup from WSL before each chat.
- **Hermes** is held to Nous Portal. Settings for other services stay behind.
- **Antigravity** needs 1.6.0 or later. **Signing in to an added account may sign
  you out of your usual one.** RMA says so before you start.
- **GitHub Copilot** takes a fine-grained token that belongs to you, not to an
  organization, and has the "Copilot Requests" permission. Classic tokens
  (`ghp_`) are refused. RMA sends the token to `api.github.com` once, when you
  save it, to ask whose it is. A GitHub with an address of its own, such as
  GitHub Enterprise with data residency, is not supported for added accounts.
  Models of your own provider (`COPILOT_PROVIDER_...`, `providers.json`) stay with
  the main account. The folders you trust may stay behind too, because Copilot
  can keep them in the same file as its login.
- **Cursor Agent** is told to keep its login in memory, so an added account never
  reads or changes the login on the computer. Cursor reads MCP servers, skills
  and plugins from your own `.cursor` folder, whichever account runs, so accounts
  share the sign-ins of your MCP servers.
- **Kilo Code** since 7.9 takes only the login on the computer for its own
  provider, and no key. So an account runs on a provider that RMA sets up for the
  same service, with Kilo's own one and all others turned off. Providers in your
  settings or a project's can't change it or run beside it. It looks the same in
  the model list. RMA reads that list from Kilo's public address about once a
  day and sends no key there. Kilo reads your settings where they are, but not a
  file that you named in `KILO_CONFIG`, and accounts share the sign-ins of your
  MCP servers. An organization's managed settings go before the account's, so RMA
  can't replace a provider set there. A new chat without a model of its own starts
  on Kilo's Auto Free.
- **Muse Code** keeps an added account's login in a file in the account's folder,
  because the system's keychain holds one Muse login for everybody. Your skills,
  agents, rules, `AGENTS.md` and settings come along, without the settings that
  name a provider, an address or a way to sign in. So an account always uses
  Meta's own service. An account that you signed in to in the browser can't be
  changed to an API key: add a second account for the key. Muse finds its folder
  through `XDG_CONFIG_HOME`, and the commands Muse runs see that variable too. A
  program that keeps its settings there, such as `git` or `gh`, does not find
  your usual ones in a chat on an added account. For subscribers, Muse turns
  Contributor mode on by itself, which lets Meta use what you send. RMA does not
  change it: your saved choice comes along, and you change it in Muse's own
  `/settings`.
- **Freebuff** runs on Windows only. A new account starts with a copy of your
  Freebuff settings, without the connection to a model key of your own.

## Where things are kept

Everything is under RMA's data folder, `~/.openremote` unless `RMA_DATA_DIR` or
`OPENREMOTE_DATA_DIR` names another one:

| Path | What it is |
|---|---|
| `app-accounts/<app>/registry.json` | Names, order and state of the accounts, and the ID that a reconnect is checked with. No login |
| `app-accounts/<app>/homes/<account>/` | The App's own folder for that account: its login, its chats, and the setup that came along |
| `app-accounts/<app>/sign-ins/` | Sign-ins that are under way, for Apps whose login is checked before it is saved |
| `app-accounts/<app>/keys/` | Keys, for Apps that take one: encrypted for your user on Windows, in a file only you can read elsewhere |

A login file is as well protected as the App makes it. RMA keeps these folders
readable for your user only, does not sync them, and does not send them to
another device. Another of your devices sees the names, order and state of the
accounts, except for ChatGPT plans ([trust model](cloud-trust-model.md)).

Disconnecting erases the login. Claude Code, OpenCode and plugin Apps are asked to
sign out first, and RMA tries again at its next start if they could not. The
folder stays, because the chats are in it. Deleting also removes the setup that
RMA put there: links and settings files, with what the App changed in them.

## For contributors

The store, the sign-in runner, the routes and the console are the same for every
App. What differs is in one adapter for each: `AccountApp` in
`daemon/crates/openremote-daemon/src/app_accounts/apps/mod.rs`. For a plugin's
App, the manifest takes its place ([Accounts](harness-plugins.md#accounts)).

An adapter says:

- **`custody`**: `Staged` when the App signs in to a temporary folder and only a
  checked login is saved, `InPlace` when it signs in to the account's own folder
  and nothing is moved, `Key` when RMA keeps a key.
- **`login`**: the command, or the exchange, that signs in. `Login::Muse` signs in
  over the App's own protocol. Its view sets `takes_key` while a key may be pasted,
  and a request from another device neither sees that nor can send one.
- **`prepare`**: which of the person's files are linked, copied or merged into the
  account. It runs before every start and never brings a credential. **`brought`**
  names what it puts there, so that deleting the account can take it out.
- **`launch`**: the arguments and variables that start the App on the account, and
  the variables to remove. Every variable that names another credential or service
  belongs in `remove_env`.
- **`identity`**, and **`status`** where only the App can tell: who is signed in. An
  answer that can't be read is an error, never a "signed out".
- **`sign_out`** and **`credential_files`**: how a login goes away.
- **`models`** with **`reports_models`**, and **`reports_usage`**: what the account can
  report about itself. The console reads
  `GET /harnesses/{id}/accounts/{account}/models` when the App's row says
  `app_accounts.models`. The person's other devices can ask too, except about a
  ChatGPT plan. A paired phone can't.
- **`returns_here`**: the sign-in page ends on an address of the App's own computer.
  RMA then takes that address from the person and requests it there, if its port,
  path and `state` are those of the page the App printed.

Rules that hold for all of them:

1. A driver that can't apply an `AccountLaunch` refuses before it starts anything
   (`refuse_account`). It applies the launch last, after its own variables.
2. A chat on an account never falls back to another credential. Test it with a
   key of the machine in the environment and the account's login missing.
3. Nothing an App says about an account is logged or passed on in an error. It can
   name the person or hold a token.
4. RMA never opens the login of a Claude Code account.
5. Tests use made-up logins in temporary folders, never a real sign-in.

`tests/common/accounts.rs` signs a made-up account in, and
`tests/e2e_account_chats.rs` starts chats on it, here and from another device. The
[mock preview](mock-preview.md#app-accounts) shows the console's side.

When an App has been tried with a real account, change "What has been tried" at
the top of this page.
