# OpenRemote console, December 7

## Direction

Three desktop sketches compared: Signal Room (lit visors), Sticker Drawer (flat color cutouts), and Switchboard (text-first station list). Signal Room carries a recognizable bot from browsing to creating to working, without making the console feel like a game. The cutout route looked less rooted in the app, and the text-first route did not solve recognition.

The unchanged console foundations are Inter, Geist Mono, the neutral rails, and the existing green for state. Bots has a darker ink canvas, the stage is #22202b, the console is otherwise flat, and the primary action is #ddd1ff with dark ink. Faces have individually authored silhouette and expression paths; their color is not used as the sole signal for anything. New faces persist using the existing avatar field. Saved initials and old templates do not require a migration.

## Changes by surface

- First row: Bots and More tools. Work holds Board, Activity feed, and Issues. Setup holds Automations, Skills, and Plugins. Browser is contextual; existing route IDs are unchanged.
- Bots: one first-run action, a brief-first editor, a face picker, filterable templates and a flat roster. Approval remains visible. Edit and import keep the existing memory, connectors, access, and import behavior.
- Board: filled lanes with distinct task surfaces; no outlined lane around every outlined task. Feed uses dated rows, not cards. Skills, Issues, ACP, and quotas use flat catalog rows or disclosure surfaces.
- Contextual features: softened automation setup, teleport/preflight, rewind/side chat, questions, diff comments, and web push. Keep focus rings, destructive confirmation, security warnings, and important choice states.

## Review

A fresh desktop review scored the first version 7.5/10 (Delight 8, Interaction 7, Visuals 7.5). The orbit and broad haze were the weakest visual note; they distracted from the faces. The second pass removed the orbit, moved color to the faces, quieted the More tools control, replaced the external-looking template arrow, and distinguished the disabled Create action. The face picker now opens from the face itself; keyboard focus goes to the name without having to cross the preferences.

Mock-browser verification covers keyboard menu navigation, creation and appearance, template prefill, memory and access panels, Board-to-Feed flow, and a 390px creation dialog. Native Tauri window behavior, real daemon and connector operations, and end-to-end device/push behavior are not established by the mock preview.
