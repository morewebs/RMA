# @morewebs/openremote-sdk

Zero-dependency JavaScript and TypeScript client for the local OpenRemote daemon HTTP and Server-Sent Events API.

Licensed under `AGPL-3.0-only`.

## Usage

```js
import { OpenRemoteClient } from '@morewebs/openremote-sdk';

const client = new OpenRemoteClient({
  baseUrl: 'http://127.0.0.1:4096',
  token: process.env.OPENREMOTE_TOKEN,
});

const health = await client.health();
const chat = await client.chats.create({ app: 'claude', workspace: process.cwd() });
await client.chats.send(chat.id, 'Summarize recent changes');

for await (const event of client.chats.stream(chat.id, { after: 0 })) {
  console.log(event.id, event.data);
}
```

## API

- `client.health()` - `GET /healthz` (open loopback check; omits bearer token)
- `client.openapi()` - `GET /openapi.json`
- `client.capabilities()` - `GET /capabilities`
- `client.chats.list()` / `create()` / `get()` / `send()` / `stop()` / `fork()` / `snapshots()` / `revert()` / `wake()` / `recovery()` / `stream()`
- `client.machines.list()` / `get()`
- `client.bots.list()` / `templates()`
- `parseSseStream(stream, { signal })` - standalone async-generator SSE parser

## Testing

```sh
node --test packages/sdk/index.test.mjs
```
