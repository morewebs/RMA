# @morewebs/rma-sdk

Zero-dependency JavaScript and TypeScript client for the local RMA daemon HTTP and Server-Sent Events API.

Licensed under `Apache-2.0`.

## Quickstart

Auto-discover the running local daemon (reads `RMA_API_URL` / `OPENREMOTE_API_URL`, `RMA_TOKEN` / `OPENREMOTE_TOKEN`, or the files `mcp-port` and `token` in `RMA_DATA_DIR` / `OPENREMOTE_DATA_DIR`, by default `~/.openremote`):

```js
import { RmaClient } from '@morewebs/rma-sdk';

const client = await RmaClient.connect();
const health = await client.health();
const chat = await client.chats.create({ app: 'claude', workspace: process.cwd() });
await client.chats.send(chat.id, 'Summarize recent changes');

for await (const event of client.chats.stream(chat.id, { after: 0 })) {
  if (event.data.type === 'message.delta') process.stdout.write(event.data.text);
  if (event.data.type === 'turn.completed') break;
}
```

The stream stays open after a turn, so leave the loop on `turn.completed`.

Or connect explicitly (works in both Node and browser/edge runtimes):

```js
import { RmaClient } from '@morewebs/rma-sdk';

const client = new RmaClient({
  baseUrl: 'http://127.0.0.1:4096',
  token: process.env.OPENREMOTE_TOKEN,
});
```

`OpenRemoteClient` and `OpenRemoteError` remain exported as exact aliases of `RmaClient` and `RmaError`.

## API

- `RmaClient.connect(options?)` / `discoverDaemon(options?)` - auto-discover local daemon URL and token in Node
- `client.health()` - `GET /healthz` (open loopback check; omits bearer token)
- `client.openapi()` - `GET /openapi.json` (Bearer auth)
- `client.capabilities()` - `GET /capabilities`
- `client.request(method, path, opts?)` - call any daemon endpoint directly
- `client.chats` - `list`, `create`, `get`, `delete`, `send`, `queue`, `steer`, `interrupt`, `stop`, `resume`, `setSettings`, `rename`, `regenerateTitle`, `fork`, `snapshots`, `revert`, `wake`, `recovery`, `decisions`, `answerDecision`, `stream`
- `client.harnesses` - `models`, `refreshCatalog`
- `client.plugins` - `list`, `stage`, `installStaged`, `cancelStaged`, `setEnabled`, `remove`, `getSettings`, `saveSettings`, `request`, `readFile`
- `client.marketplaces` - `list`, `add`, `catalog`, `refresh`, `setEnabled`, `remove`
- `client.mcpServers` - `list`, `add`, `remove`, `setEnabled`, `acknowledgeKey`
- `client.automations` - `list`, `create`, `remove`, `setEnabled`, `run`, `triggerWebhook`
- `client.projects` - `list`, `create`, `remove`
- `client.skills` - `list`, `toggle`
- `client.modelEndpoints` - `list`, `create`, `remove`, `setEnabled`, `setDefault`, `models`
- `client.machines` - `list`, `get`, `create`, `remove`
- `client.bots` - `list` (`{ bots }`), `templates` (`{ templates }`), `get`, `create`, `update`, `remove`, `getSoul`, `setSoul`, `getMemory`, `setMemory`, `memoryHistory`, `undoMemory`, `getAcl`, `setAcl`, `checkAcl`, `getConnectors`, `setConnectors`, `checkGuard`, `activity`, `import`
- `client.pairing` - `phones`, `mintCode`, `mintWorkspaceCode`, `cancel`, `revoke`
- `client.receipts` - `get`
- `parseSseStream(stream, { signal })` - standalone async-generator SSE parser

Every call that changes something carries a request id, so that a repeated call runs once. The client makes one up. To choose it yourself, pass `{ requestId }` as the last argument.

## Testing

```sh
node --test packages/sdk/index.test.mjs
```
