# Sidebar Attention Implementation Plan

> **For agentic workers:** Use inline plan execution. Steps use checkbox syntax for tracking.

**Goal:** Make the sidebar explain why a chat needs attention without asking the user to open every waiting chat.

**Architecture:** The authenticated chat-list snapshot projects the oldest blocking decision and the number of blockers per waiting chat. The sidebar combines that snapshot with newer events it has already received; no per-chat history reads or cache. A distinct navigation row keeps answering and approving inside the chat.

**Tech stack:** Rust/Axum, React, existing sidebar tokens and Chromium fixture.

**Design:** Use the sidebar charcoal (#171717), primary (#e8e8e8), secondary (#a3a3a3), and mauve (#a39bb8) with Inter. Put the reason first, the request on two readable lines, and the chat title and App mark below. Save a narrow gutter for the actions menu; do not reserve two hover shortcuts or make width change on hover. Give the section one accent edge, not a stack of decorative cards.

## Work

- [x] Verify the chat-list snapshot contains a minimal question preview while pending and no preview after a reply. Do not serialize permissions, options, command input, or answers in its attention field.
- [x] Replace the sidebar cache with a projection that handles a newer live answer, a new blocker, a fresh poll and older status-only payloads. Preserve search, keyboard order, and offline behavior.
- [x] Give attention its own row content inside the existing chat navigation and actions. Keep the category visible when privacy mode masks the question and the chat title.
- [x] Exercise mixed requests, the original long title and prompt, keyboard navigation, narrow layout, and resolution in the real frontend fixture. Run the Rust and console tests and builds.

## Verification

1,806 console tests, 3 daemon attention tests, 50 daemon fixture integration tests, both bundle builds, and the Chromium desktop and narrow-width smoke checks passed. No live Cloud connection or physical device was tested. Legacy chat lists can identify a wait by status; without the new snapshot they need a loaded chat transcript to preview the request.
