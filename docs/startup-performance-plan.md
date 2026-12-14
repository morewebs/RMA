# Making RMA start faster

## The problem today

When you open RMA, the window appears quickly - then nothing is usable for
several seconds while the app waits for its background helper (called the
daemon in the code) to finish checking every installed coding app. On this
machine that wait measured about 5 seconds on a cold start and about 3
seconds on a warm start, and a machine with more apps installed can wait
longer. Most of that time the user is simply staring at a waiting screen.

## What "started" should mean

RMA counts as started when the workspace is on screen and you can type in
the new-chat box - not when every background check has finished. Checking
which apps are installed, which versions they are, and whether each one is
signed in is background work. It should happen around the user, not in
front of them.

## Decisions we are locking in

1. **Workspace first, checks in the background.** The app answers right away
   with what it already knows - which apps are installed on this machine -
   and fills in the details (version, sign-in state) as the checks finish,
   a few seconds later, while the user is already working.
2. **The app you use most gets checked first.** The order is: the app from
   your most recent chat, then Claude Code, Codex, OpenCode, Pi, and Grok.
   After those: Antigravity, Kilo, Freehand, installed plugins, and any
   other configured apps. Claude Code in particular must never be the thing
   the user is left waiting on.
3. **A few checks at a time, in that order.** Starting every check at once
   piles heavy programs onto the machine (and trips antivirus scans) and
   would fight with the window drawing itself. A small number run together,
   the most important ones first.
4. **Least important details come last.** Version numbers for rarely used
   apps, setup helpers, and fallback sign-in checks still run - they just
   run after the important ones, in the background.
5. **Nothing shows "loading" just because a background check is unfinished.**
   If the sign-in state of an app is not known yet, the user is not blocked;
   starting a chat will surface any real problem the normal way. Unknown is
   treated as unknown, never as broken.
6. **A fresh check always wins.** If something changes while startup checks
   are still running - for example the user installs an app or signs in -
   that newer result replaces anything the startup checks later produce.
   Stale results never overwrite fresh ones.
7. **Installing and signing in still check immediately.** When the user
   installs an app, signs in, or changes a plugin, the app re-checks right
   away and waits for the answer, exactly as today. Only the automatic
   startup checks move to the background.
8. **Closing during startup checks is fine.** Quitting the app in the first
   seconds stops the leftover checking cleanly; nothing is left running.

## What the user will notice

- The window opens and the workspace is usable almost immediately, instead
  of after a multi-second wait.
- The app list is there from the first moment. Details for the most recent
  app and for Claude Code fill in first, typically within a couple of
  seconds; less-used apps fill in after.
- For a few seconds, a rarely used app may show less detail than usual
  (for example no version number yet). It becomes complete on its own,
  without a refresh.
- Sending a first message is never held up by checks for other apps.

## How we will know it worked

On this machine, measured the same way as the numbers above:

- Time from launching to the workspace being usable: under 2.5 seconds,
  cold and warm (today: about 5.2s cold, 3.0s warm).
- Claude Code - or the most recently used app, if different - shows its
  full details ahead of every other app.
- The new-chat box never sits on a loading state waiting for apps.
- A minute after launch, every app's details are present and correct.
- Installing an app and signing in still update the app list immediately.

Each startup also records how long its phases took, so if RMA slows down
again later, the slow part is visible instead of guessed.

## Scope

This is only about startup speed. No screens change, no features are added
or removed, and saved chats and settings are untouched. The window already
paints quickly, so the drawing and loading screens are not being revisited
here. One thing stays open until measured on a slower machine: the exact
target times there, which we will confirm after the first measurement.
