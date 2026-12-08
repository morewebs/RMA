# Chat Question Experience Implementation Plan

> **For agentic workers:** Execute inline and verify each step.

**Goal:** Ask questions in the chat with explicit selection and submit, keep the original question and reply in history, and preserve unsent messages while a question blocks the turn.

**Architecture:** Fold the daemon's decision kind and native request into the rail. Normalize questions in one reader shared by the live card, history, sidebar, and Markdown export. Keep existing plain choice IDs intact and carry grouped answers in a versioned string through the existing answer event and back to each driver.

**Tech stack:** React, native form controls, Node tests, Rust fixture and driver tests.

**Spec:** OpenRemote question UX request and its attached interaction references.

## Review focus

- Multiple questions, labels with commas, custom answers, and native skips must not lose information.
- Answer failures retain selections; remote or interrupted answers cannot leave a live card stranded.
- A source without structured response support keeps its existing choice IDs.
- Composer drafts and existing queued messages are distinct; an answer must never send either by surprise.
- History, sidebar, and export should describe the same question in the App's words.

## Steps

- [x] Add regressions for question replay, native response encoding, and composer/queue behavior.
- [x] Implement question rendering and answer mapping, then exercise the relevant entry points.
- [x] Review nearby chat interactions for the next concrete polish work.

## What surfaced in the first polish pass

- **Reading position:** the rail followed every new row or status change, even while someone was reading history. The rail now follows only at the end. When a new question takes most of the pane, it opens at the prompt instead of its last choice.
- **Two records for one interaction:** Claude sends both a raw tool call and a question. Conversation view now shows the question once; full Markdown still preserves the raw activity.
- **Editing the queue could duplicate a message:** the composer used to take the text before the daemon confirmed removal, and a picture failure could strand an incomplete draft. Recover attachments and confirm removal before changing the draft.

## Lifecycle overhaul

- A prompt, queued follow-up, steer, and decision reply have separate delivery paths. While a question is open, the composer's Send dismisses it by interrupting the waiting turn and delivers the draft as a new message as soon as the App closes that turn. It does not answer the question or join the queue. The daemon checks for a pending question under the session order lock and does not dismiss a separate approval.
- `POST /decisions/{id}/answer` accepts either the existing `choice` string or a typed `reply` (`answers`, `skip`, or `text`). The stored answer and replay event include the typed reply; the old choice value remains for older readers and drivers.
- Claude exposes an explicit **Reply to question with draft** action using its [general reply](https://code.claude.com/docs/en/agent-sdk/user-input#response-format). It targets the decision ID, accepts text only, and clears only the sent draft after acknowledgement.
- Codex resolution and OpenCode question/form closure retire the specific request without manufacturing an answer. A later decision is not unblocked by an event for an earlier one.
- Unsubmitted answers follow the decision across chat or pane changes, in local memory only. Pending values are never put in a transcript or synced to another device.

## Next polish passes

1. **Treat multi-field OpenCode forms as a real product surface.** `map_form` still picks one choice field. Add field eligibility, validation, defaults, and conditional fields as a complete form, not as guesses from option lists. Give credential-bearing input a non-transcript path before allowing arbitrary form text.
2. **Exercise native surfaces.** Verify the question and draft flows on a physical phone with its keyboard open, and test an externally closed question across two connected devices.
