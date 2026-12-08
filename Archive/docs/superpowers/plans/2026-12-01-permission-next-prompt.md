# Permission on the Next Prompt Implementation Plan

> **For agentic workers:** Execute inline with verification after each task.

**Goal:** Save permission changes for every App without stopping the chat or interrupting its current reply.

**Architecture:** The stored word is the next-turn choice. The supervisor binds that word before opening a direct or queued turn; Grok uses its next process and other Apps replace their driver only between turns. Keep the same chat and resume the existing conversation when one exists.

**Tech stack:** Rust supervisor and fixture agents, React composer, HTTP and SSE integration tests.

- [x] Replace the persistent-App 409 regression with an active-turn, queued-prompt check. Verify the fixture sees the new launch word and the conversation ID stays the same.
- [x] Serialize process replacement with turn boundaries and ignore the retired process's events. Preserve the queue until replacement succeeds.
- [x] Make the permission picker and command offer the same next-prompt behavior for Apps with selectable modes; update the API documentation and verify the composer build.
