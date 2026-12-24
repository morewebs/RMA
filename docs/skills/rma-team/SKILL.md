---
name: rma-team
description: Delegate tasks from any agent harness (Claude, Codex, OpenCode, Pi, Grok, Antigravity) to workers on any other harness via RMA.
---

# Cross-Harness Agent Orchestration (`rma-cli team`)

When RMA spawns a session, `RMA_CHAT_ID` and `RMA_DATA_DIR` are already set in your environment. You can spawn, inspect, steer, diff, and clean workers on any installed harness with near-zero context overhead.

## Lead workflow

1. Discover ready harnesses and models (only when needed):
   `rma-cli team harnesses [harness]`
2. Spawn parallel workers in isolated git worktrees (non-blocking, returns worker ID + branch):
   `rma-cli team spawn --harness codex --workspace worktree --start-id task-1 --brief "Implement auth tests"`
   Use `--workspace inherit` only when workers must share the current directory. Pass `--wait 40` to run and wait in one call. The report also reaches your chat as a message, so you can end your turn instead of waiting.
   A worktree starts from your last commit in the same subfolder you work in; commit first if the worker needs your uncommitted changes (the spawn answer's `note` says when you have some).
3. Wait for workers without polling (each wait is at most 240 seconds for a chat on Codex, 110 on Claude Code and 40 on other Apps, ends as soon as there is a report or a message for you, and names only workers that changed; `team list` has them all):
   `rma-cli team wait --mode all --timeout 40` (or `--agent <id> --mode any`)
4. Inspect diffs, transcripts, or steer active workers:
   `rma-cli team list`
   `rma-cli team diff <id> [--stat] [--path src/a.rs] [--page 2]` (a long diff opens with the list of files)
   `rma-cli team read <id> [--tail 5] [--before 12]` (its newest message by default; the answer gives the number for earlier ones)
   `rma-cli team message <id> "Focus on edge cases" [--steer]`
   An interrupt, a stop or a failed turn holds the worker's queue: nothing queued runs until it is released. `--release` queues your message and releases the queue; `--steer` sends yours now and leaves the held ones waiting. At most 3 of your messages wait in one worker's queue at a time; wait for it to read them, or use `--steer`.
5. Lifecycle & cleanup:
   `rma-cli team interrupt <id>` (pauses turn, keeps worker alive, holds its queue)
   `rma-cli team resume <id>` (resumes a stopped worker)
   `rma-cli team stop --agent <id>` / `rma-cli team stop-all`
   `rma-cli team clean <id> [--force]` (stops an idle worker and removes its worktree directory; keeps branch. Clean refuses while the worktree holds work no branch keeps (uncommitted changes, or commits on a detached HEAD) or git cannot read it; `--force` deletes it)

## Worker workflow

Put your final result or blocker in your final reply; RMA delivers it automatically to your lead.
For mid-turn progress or blockers (at most once every 15s):
`rma-cli team report "Blocked on missing fixture" --status blocked`

## Guardrails

- Always pass `--workspace worktree` for parallel code-editing workers.
- Pass `--start-id <unique-key>` when retrying spawns so a network retry never starts duplicates. A replayed start answers `"replayed": true` with the worker's `status`; resume a stopped one, or use a new key to start another.
- Never inspect or message chats outside your own team tree.
