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
| `GET /sessions/{id}/git` | Branch, upstream, ahead and behind, changed files (at most 500), the remote without credentials, the chat's RMA worktree, and the commits a pull request would carry, measured against the remote's default branch (else where the worktree started), so a push does not empty them |
| `GET /sessions/{id}/git/diff` | The diff against `HEAD`, untracked files included, through a copy of the index, so your staging area is untouched. Capped at 512 KB |
| `POST /sessions/{id}/git/commit` | Stages everything and commits with the message on stdin. Refused while a turn runs in any chat in the repository (checked again after waiting its turn), and when nothing changed. Hooks run, with ten minutes to finish |
| `POST /sessions/{id}/git/push` | Pushes the branch by name, `refs/heads/<branch>:<upstream>` with no `+`, so neither a matching push nor a forcing refspec in your config applies; `-u` the first time. Never prompts for a credential |
| `POST /sessions/{id}/git/pr` | Pushes when needed, then `gh pr create` with the body on stdin, after letting other writes to the repository go ahead. GitHub only, with this machine's `gh` sign-in |
| `POST /sessions/{id}/git/worktree/remove` | Moves the chat back to its folder and removes the worktree. Refused while it holds uncommitted or untracked files, while other repositories (submodules) are checked out inside it, while a rebase, merge, cherry-pick, revert or bisect is in progress, on a detached HEAD whose commits no ref holds, and while another live chat works there. Files git ignores are listed first (`code: ignored-files`) and go only with `discard_ignored: true`. The branch is deleted only when the folder's checkout already has every commit on it. When Windows keeps a file in use after git has unregistered the worktree, the record goes and the answer names the folder left on disk |

Git runs with a deadline and bounded output; at the deadline its whole process tree is stopped, so a hook cannot keep `index.lock`. One write at a time runs per repository. A records file that does not parse is reported, never overwritten. Peers reach these routes at the Chat tier (`docs/cloud-trust-model.md`); guest-paired phones reach none of them.

## Not yet

AI-written commit messages and pull request bodies, other forges (GitLab, Forgejo, Gitea, Bitbucket, Azure DevOps), and choosing which files to stage.
