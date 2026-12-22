# Parity status

State of each work item on `coucou/build`.

- **Built**: does what the item asks in the console. Anything left is named.
- **Partial**: some of it works, or its rules exist with nothing calling them.
- **Blocked**: nothing usable yet, and the interface does not claim otherwise.

"Daemon" and "shell" mean Rust work. Nothing here has been checked in the
installed desktop app or on a phone.

## Approvals, live steps, cues and sounds

| Work item | State | Still needs |
| --- | --- | --- |
| 1. Live chat facts: states, now line, last line | Partial | A daemon summary so running chats that are not loaded get the line; a status-dot pulse on rows. |
| 2. Live diff counts and the latest change | Partial | The diff card for the strip or island; Open in editor; "Diff too large" in the chat card; a caller for the history of 50 diffs kept for 1 hour. |
| 3. Request line, shared card, keys, click guard | Partial | The shared request card; Esc as Later; the watched cap (its follow-and-restore and cap rules have no caller). |
| 4. Needs you strip, Later, hide when away | Blocked | Overlay window and idle time (shell). The strip rules are tested and unused. |
| 5. Finished, failed, limited moments; who may interrupt; quiet when looking | Partial | Done and failed cards; an any-chat setting; a watched-window check; callers for most of the alert rules; no card for a usage limit. |
| 6. Cues for requests, questions, finishes, failures, limits | Partial | The user's own sound files with Open or Reload folder; the global mute key; replaying the approval cue for the next request. |
| 7. Go to the waiting request | Partial | System-wide hotkey, lifting Quiet and restoring from the tray (shell). |
| 8. Always allow, with the list of remembered rules | Blocked | Claude driver and daemon. |
| 9. Plan approval | Partial | The three mode choices (driver); a visual check of the plan card. |
| 10. Secret files are not allowed from a quick card | Partial | The daemon refusing an allow from another device; a visual check of the warning. ACP requests are not flagged. The request card and the Studio door follow the rule. |
| 11. Watched requests: Allow or Deny, questions, Answer in App | Blocked | The relay for chats started outside RMA, and the daemon policy. |
| 12. Settled elsewhere and the timed-out marker | Partial | Watched settle rules, the 110 s clock and the marker (daemon). |
| 13. Start Claude Code in your own terminal | Blocked | A shell command and the folders of outside sessions. The folder rules are tested and unused. |
| 14. Drop a file on a chat or a session | Partial | Path quoting; watched sessions; the strip's drop list. In the dev server a drop that opens the chat loses the file (check a production build). Split panes are not checked in a browser. |
| 15. Allow these and continue | Blocked | Denial parsing, a daemon route and a process restart. |
| 16. Screen readers hear each chat's state as one sentence | Partial | Project and branch names in the label; strip labels; a pass at 130 percent font size; a Narrator and TalkBack check. |

## Companion, desktop mode and Studio

| Work item | State | Still needs |
| --- | --- | --- |
| 1. Companion engine | Built | Nothing. |
| 2. Renderer, palette, canvas host and state mapping | Built | A caller that supplies a chat's step or limit. |
| 3. The companion in the island: eyes, hover, poke, dizzy | Partial | Works in the Settings preview only. Island window and view registry, dizzy card, placement, cursor poll (shell), right-click for Looks, drag-out, closed-island behaviour. |
| 4. Emotes on events and the finished celebration | Partial | Callers for every event except choosing a look. |
| 5. Launch greeting and the first name | Partial | A caller; the island greeting card; the first name from the shell. |
| 6. Looks files, parser, folder, companion preferences | Partial | The user's looks folder and `companion.json` (shell). Preferences are kept in the console. |
| 7. Looks picker, built-ins, Auto by season | Partial | Island Looks view, Ctrl+Alt+G, tray item, folder row; a caller for the season cache. |
| 8. Companion on the desktop and falling asleep | Partial | Desktop window and cursor and idle poll (shell). Tested rules only. |
| 9. Desktop life: fly home, remembered spot, clicks | Partial | A real window (shell). Controller only. |
| 10. Drop on a window to attach it | Partial | The capture itself and a caller. Wording only. |
| 11. Waiting update tints the companion | Partial | Island update card; tray tint. |
| 12. Mood layer and work streak | Partial | An island host and idle time (shell) to feed it. |
| 13. Machine readings and hover line | Partial | Machine readings (daemon). No switch or hover line is shown. |
| 14. Dancing to music | Partial | A now-playing source and a place that draws the small face. |
| 15. The Studio page | Built | The manifest has no sidebar group; window visibility is read from the page, not the shell. |
| 16. Studio weather and live objects | Partial | Service data: weather stays fair and the frames are empty; the weather and wall switches, window tooltip and Deploys today are left out. |
| 17. Requests at the Studio door | Built | A shared request card; a visual check with a waiting request. |
| 18. Living headers | Built | A visual check of the Bots and Metrics headers; a caller for the dictation voice level. |

## Shortcuts, timer, tray, updates, onboarding and app shell

| Work item | State | Still needs |
| --- | --- | --- |
| 1. Global shortcuts: defaults and resume rule | Partial | Binding, the AltGr check, statuses, `--shortcut` and handlers (shell). The default table is unused. |
| 2. Shortcut recorder and conflicts | Partial | Settings UI. The rules are unused. |
| 3. Shortcuts on Wayland | Blocked | Shell work and a Linux machine. |
| 4. Tray menu and Pause | Blocked | Shell and daemon. |
| 5. Launch quietly and taskbar icon toggle | Blocked | Shell. |
| 6. Update consent and schedule | Partial | The schedule and its state living in the shell; Pause. |
| 7. Update card and install | Partial | Phases and percentages, install kind, size guard, passive mode, tray and system notice (shell); a real install run. |
| 8. What's new, so-far stats, support link | Partial | Sources for words, minutes saved and calls; totals from the daemon; a support address; other languages; a greeting to wait for. Check that the release entry (0.6.19) matches the version that ships it. |
| 9. Focus timer wiring | Partial | A services card and island slot; a run in the real shell. The card repeats the phase. |
| 10. OS credential store | Blocked | Daemon work and a keyring dependency. |
| 11. Settings sections, settings search, telemetry statement | Built | Nothing. |
| 12. App links | Partial | `rma://` registration (shell) and a caller for the parser. |
| 13. Plans page | Partial | The page, its routes and Cloud endpoints. |
| 14. Hidden credits | Partial | Contributor list and avatars (daemon route); the second click target on the About splash. |
| 15. Demo mode | Partial | Service glance, tray item, island hosting. |
| 16. Onboarding story and practice approval | Partial | Steps owned by other features, the step registry, the greeting delay; the name is used on the ready heading only. |
| 17. Review prompt | Partial | Play and StoreKit plugins and a caller. |
| 18. Install channels | Partial | Package install detection (shell); runs of nix, rpm, cask, winget and makepkg; publishing. Confirm that the cask's `zap` may remove `~/.openremote`, which holds chats. |

## Chat, providers, plan usage and weekly recap

| Work item | State | Still needs |
| --- | --- | --- |
| Chat 1: Ask provider crate | Blocked | Daemon. |
| Chat 2: Ask state, keys and provider routes | Blocked | Daemon. |
| Chat 3: the Ask App | Blocked | Daemon. |
| Chat 4: Settings > Ask and composer pickers | Partial | Settings tab and pickers. Only the picker rules exist, unused and not yet compared with the reference behaviour. |
| Chat 5: where-your-text-goes hint | Built | Ask and gateway fields; the daemon parity test; a visual check of the three App provider forms. |
| Chat 6: model servers | Blocked | Daemon. |
| Chat 7: more vendors and the Anthropic gateway | Partial | Pi and OpenCode presets only, with RMA's own 32768 and 4096 limits. Ask vendors and the gateway (daemon). |
| Chat 8: answering through the user's own CLIs | Blocked | Daemon. |
| Chat 9: Quick ask | Blocked | The Ask App, daemon routes and the shell. |
| Chat 10: copy button on each code block | Built | A check of the clipboard write in the desktop app. |
| Recap 1: recap engine | Partial | Folding in outside sessions (daemon); an audit of the engine. |
| Recap 2: history store and daemon wiring | Partial | The peer row for `GET /recap/history` and the outside-session seam (daemon). |
| Recap 3: Week in review in Metrics and settings | Partial | Refetch when data changes; web and phone; a Machine selector on the settings rows. |
| Recap 4: Monday card and tray item | Partial | A shell that sends `recap://open`; island, pause, outside sessions, bottom-right placement. An open card keeps the hide-project-names value it opened with. |
| Recap 5: share image | Partial | Desktop Save and Show in folder (shell); image copy checked in the desktop app. |
| Recap 6: plan usage freshness | Partial | `updated_at`, restore after restart and the 0 to 200 filter (daemon), so the age line does not show yet. |
| Recap 7: Codex free resets | Partial | The daemon probe. The row stays hidden without data. |
| Recap 8: Claude Code status line as a usage source | Blocked | Daemon, after outside sessions. |

## Languages and right to left

| Work item | State | Still needs |
| --- | --- | --- |
| 1. The language engine | Built | Nothing. |
| 2. Language row, translated search, per-script fonts and spacing | Built | Catalogs (only System and English are listed); app search result labels; checks of macOS and Linux fonts and real scripts. |
| 3. Shell strings: tray, persistence, all windows, installer languages | Blocked | Shell. |
| 4. Catalog tooling and guards | Partial | `N_` marks on data tables; guard tests reading translatable source; focus timer copy through `t()`; `shell.json` and `REVIEW.md`. |
| 5. Strings through `t()`: frame and navigation | Blocked | Not started. |
| 6. Strings through `t()`: settings and accounts | Blocked | Not started beyond the Language row and new copy. |
| 7. Strings through `t()`: chats | Blocked | Not started beyond new copy. |
| 8. Strings through `t()`: Bots, memory, artifacts | Blocked | The Bots work. |
| 9. Strings through `t()`: work views | Blocked | Not started. |
| 10. Strings through `t()`: browser, plugins, Machines, web shell, push | Blocked | Not started. |
| 11. Feature folders, overlays, shell strings and the sweep | Blocked | Items 5 to 10; shell strings. |
| 12. Right to left: engine, left-to-right islands, main window frame | Built | A check with real Arabic text. The boot skeleton stays left to right until the script runs. |
| 13. Right to left: rest of console, keys and menus | Built | A browser check of the phone and web drawers and pointer menus; the narrow desktop layout compared with left to right. |
| 14. Right to left in overlay windows | Blocked | Overlay pages. |
| 15. Android native strings | Blocked | The phone work's native strings and a Gradle build. |
| 16. Per-app language on Android | Blocked | Mobile bridge (Rust) and Kotlin. |
| 17. iPhone and Mac bundles declare the languages | Blocked | Swift strings and a Mac build. |
| 18. French | Blocked | Translation, once strings are wrapped. |
| 19. Spanish | Blocked | As above. |
| 20. Portuguese (Brazil) | Blocked | As above. |
| 21. Italian | Blocked | As above. |
| 22. German | Blocked | As above. |
| 23. Russian | Blocked | As above. |
| 24. Turkish | Blocked | As above. |
| 25. Indonesian | Blocked | As above. |
| 26. Chinese (Simplified) | Blocked | As above. |
| 27. Chinese (Traditional) | Blocked | As above. |
| 28. Japanese | Blocked | As above. |
| 29. Korean | Blocked | As above. |
| 30. Hindi | Blocked | As above. |
| 31. Bengali | Blocked | As above. |
| 32. Thai | Blocked | As above. |
| 33. Arabic | Blocked | As above. |
| 34. Ship every language | Blocked | Items 3, 5 to 11 and 14 to 33. |

## Open across items

`src/needs-you.js` and the caught-up check in
`src/features/notify/signals.js` compare a chat's last folded sequence number
with `attention_head`, which is the next number to be used. A caught-up
transcript therefore never counts as newer than the list there.
`src/features/attention/live.js` compares it correctly.
