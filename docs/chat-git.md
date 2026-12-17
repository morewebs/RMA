# A chat's own git

Two things let a chat work on a branch without touching the folder you work in, and finish that work without a terminal.

## New worktree

New chat shows **New worktree** once the chosen project's folder is in a git repository. With it on, the daemon runs `git worktree add -b rma/chat-<8 hex>` from the folder's current commit into `<data>/chat-worktrees/c-<8 hex>`, and the chat starts in the same subfolder there. The chat's first note names the branch, and says when uncommitted changes in your folder stayed behind.

- The choice is remembered on this device (`worktree-choice.js`). The daemon makes a worktree only for a folder in git, never for a Bot chat, and refuses with the reason otherwise (422).
- Each worktree is recorded in `<data>/chat-worktrees.json`. `Session` does not change shape, and team workers' `<data>/worktrees` folder is never shared.
- A chat that fails to start takes its fresh worktree back with it.

## The Git side of the Changes view

`/diff` opens the Changes view. Its **Git** side reads the chat's folder where the chat runs (this computer, or the machine running a synced chat):

| Route | What it does |
|---|---|
| `GET /sessions/{id}/git` | Branch, upstream, ahead and behind, changed files (at most 500), the remote without credentials, the commits a pull request would carry, and the chat's RMA worktree |
| `GET /sessions/{id}/git/diff` | The diff against `HEAD`, untracked files included, through a copy of the index, so your staging area is untouched. Capped at 512 KB |
| `POST /sessions/{id}/git/commit` | Stages everything and commits with the message on stdin. Refused while a turn runs, and when nothing changed |
| `POST /sessions/{id}/git/push` | Pushes the branch, with `-u` the first time. Never forces, never prompts for a credential |
| `POST /sessions/{id}/git/pr` | Pushes when needed, then `gh pr create` with the body on stdin. GitHub only, with this machine's `gh` sign-in |
| `POST /sessions/{id}/git/worktree/remove` | Moves the chat back to its folder and removes the worktree. Refused while it holds uncommitted or untracked files. The branch is deleted only when the folder's checkout already has every commit on it |

Git runs with a deadline and bounded output. One write at a time runs per machine. Peers reach these routes at the Chat tier (`docs/cloud-trust-model.md`); guest-paired phones reach none of them.

## Not yet

AI-written commit messages and pull request bodies, other forges (GitLab, Forgejo, Gitea, Bitbucket, Azure DevOps), and choosing which files to stage.
