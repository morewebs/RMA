/**
 * Zero-dependency client for the local RMA (OpenRemote) daemon HTTP and SSE API.
 *
 * Uses the daemon's real loopback routes (no `/api/` prefix) with Bearer auth
 * kept private inside the client instance so serialization or logging never
 * leaks the token.
 */

const MAX_SSE_LINE_CHARS = 1024 * 1024;

/** Structured error thrown when the RMA daemon returns a non-2xx reply. */
export class OpenRemoteError extends Error {
  /**
   * @param {string} message
   * @param {{ status: number, method: string, path: string, code?: string | null, body?: unknown }} detail
   */
  constructor(message, detail) {
    super(message);
    this.name = 'OpenRemoteError';
    this.status = detail.status;
    this.method = detail.method;
    this.path = detail.path;
    this.code = detail.code ?? null;
    this.body = detail.body ?? null;
  }
}

export const RmaError = OpenRemoteError;

function makeRequestId() {
  if (globalThis.crypto && typeof globalThis.crypto.randomUUID === 'function') {
    return globalThis.crypto.randomUUID();
  }
  return `req-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

function encodeSegment(value, label) {
  const text = String(value ?? '').trim();
  if (!text) {
    throw new TypeError(`${label} must be a non-empty string`);
  }
  return encodeURIComponent(text);
}

function encodeFilePath(relPath) {
  const clean = String(relPath ?? '').trim().replace(/^\/+/, '');
  if (!clean) {
    throw new TypeError('file path must be a non-empty relative path');
  }
  return clean
    .split('/')
    .map((part) => encodeURIComponent(part))
    .join('/');
}

/**
 * Discover a running local RMA daemon's loopback URL and Bearer token in Node.
 *
 * Checks explicit options, environment variables (`RMA_API_URL` /
 * `OPENREMOTE_API_URL`, `RMA_TOKEN` / `OPENREMOTE_TOKEN`, `OPENREMOTE_DATA_DIR`),
 * and then `<dataDir>/mcp-port` and `<dataDir>/token` (default `~/.openremote`).
 *
 * @param {{ baseUrl?: string, token?: string, dataDir?: string, env?: Record<string, string | undefined> }} [options]
 * @returns {Promise<{ baseUrl: string, token: string | null, dataDir: string }>}
 */
export async function discoverDaemon(options = {}) {
  const env = options.env ?? (typeof process !== 'undefined' ? process.env : {});
  const [{ readFile }, os, path] = await Promise.all([
    import('node:fs/promises'),
    import('node:os'),
    import('node:path'),
  ]);

  const dataDir =
    options.dataDir ??
    env.OPENREMOTE_DATA_DIR ??
    path.join(os.homedir(), '.openremote');

  let baseUrl = options.baseUrl ?? env.RMA_API_URL ?? env.OPENREMOTE_API_URL ?? null;
  if (!baseUrl) {
    const portFile = path.join(dataDir, 'mcp-port');
    let rawPort;
    try {
      rawPort = (await readFile(portFile, 'utf8')).trim();
    } catch {
      throw new Error(
        `Could not find running RMA daemon port file at ${portFile}. Start RMA or pass baseUrl / OPENREMOTE_API_URL.`,
      );
    }
    const port = Number(rawPort);
    if (!Number.isInteger(port) || port <= 0 || port > 65535) {
      throw new Error(`Invalid port "${rawPort}" in ${portFile}`);
    }
    baseUrl = `http://127.0.0.1:${port}`;
  }

  let token = options.token ?? env.RMA_TOKEN ?? env.OPENREMOTE_TOKEN ?? null;
  if (!token) {
    try {
      const rawToken = (await readFile(path.join(dataDir, 'token'), 'utf8')).trim();
      if (rawToken) token = rawToken;
    } catch {
      token = null;
    }
  }

  return {
    baseUrl: baseUrl.trim().replace(/\/+$/, ''),
    token,
    dataDir,
  };
}

/**
 * Parse a ReadableStream (or AsyncIterable of Uint8Array / string chunks) of
 * Server-Sent Events into structured event objects.
 *
 * Handles arbitrary chunk boundaries, multi-byte UTF-8 splits, both CRLF and
 * LF newlines, multi-line `data:` blocks, and `: comment` keep-alives.
 *
 * @param {ReadableStream<Uint8Array> | AsyncIterable<Uint8Array | string>} stream
 * @param {{ signal?: AbortSignal }} [options]
 * @returns {AsyncGenerator<{ id: string | null, event: string | null, rawData: string, data: unknown }>}
 */
export async function* parseSseStream(stream, options = {}) {
  const { signal } = options;
  const decoder = new TextDecoder('utf-8', { fatal: false });
  let buffer = '';
  let droppingOverlong = false;
  let id = null;
  let event = null;
  /** @type {string[]} */
  let dataLines = [];

  const flushEvent = () => {
    if (dataLines.length === 0 && event === null) {
      id = null;
      return null;
    }
    const rawData = dataLines.join('\n');
    dataLines = [];
    let parsed = null;
    if (rawData.length > 0) {
      try {
        parsed = JSON.parse(rawData);
      } catch {
        parsed = null;
      }
    }
    const out = { id, event, rawData, data: parsed };
    id = null;
    event = null;
    return out;
  };

  const handleLine = (line) => {
    if (line === '') {
      return flushEvent();
    }
    if (line.startsWith(':')) {
      return null;
    }
    const colon = line.indexOf(':');
    let field;
    let value;
    if (colon === -1) {
      field = line;
      value = '';
    } else {
      field = line.slice(0, colon);
      value = line.slice(colon + 1);
      if (value.startsWith(' ')) {
        value = value.slice(1);
      }
    }
    if (field === 'id') {
      id = value;
    } else if (field === 'event') {
      event = value;
    } else if (field === 'data') {
      dataLines.push(value);
    }
    return null;
  };

  const processText = (text) => {
    /** @type {Array<{ id: string | null, event: string | null, rawData: string, data: unknown }>} */
    const ready = [];
    let start = 0;
    while (start < text.length) {
      const nl = text.indexOf('\n', start);
      if (nl === -1) {
        const tail = text.slice(start);
        if (!droppingOverlong) {
          if (buffer.length + tail.length > MAX_SSE_LINE_CHARS) {
            droppingOverlong = true;
            buffer = '';
          } else {
            buffer += tail;
          }
        }
        break;
      }
      const segment = text.slice(start, nl);
      start = nl + 1;
      if (droppingOverlong) {
        droppingOverlong = false;
        buffer = '';
        continue;
      }
      if (buffer.length + segment.length > MAX_SSE_LINE_CHARS) {
        buffer = '';
        continue;
      }
      let line = buffer + segment;
      buffer = '';
      if (line.endsWith('\r')) {
        line = line.slice(0, -1);
      }
      const ev = handleLine(line);
      if (ev) {
        ready.push(ev);
      }
    }
    return ready;
  };

  const isReadableStream =
    stream && typeof (/** @type {ReadableStream} */ (stream)).getReader === 'function';

  if (isReadableStream) {
    const reader = /** @type {ReadableStream<Uint8Array>} */ (stream).getReader();
    const onAbort = () => {
      reader.cancel().catch(() => {});
    };
    if (signal) {
      if (signal.aborted) {
        onAbort();
        return;
      }
      signal.addEventListener('abort', onAbort, { once: true });
    }
    try {
      while (true) {
        if (signal?.aborted) {
          return;
        }
        const { done, value } = await reader.read();
        if (done) {
          break;
        }
        const text = typeof value === 'string' ? value : decoder.decode(value, { stream: true });
        for (const ev of processText(text)) {
          yield ev;
        }
      }
    } finally {
      if (signal) {
        signal.removeEventListener('abort', onAbort);
      }
      reader.releaseLock();
    }
  } else {
    for await (const chunk of /** @type {AsyncIterable<Uint8Array | string>} */ (stream)) {
      if (signal?.aborted) {
        return;
      }
      const text = typeof chunk === 'string' ? chunk : decoder.decode(chunk, { stream: true });
      for (const ev of processText(text)) {
        yield ev;
      }
    }
  }

  const tail = decoder.decode();
  if (tail) {
    for (const ev of processText(tail)) {
      yield ev;
    }
  }
  if (buffer.length > 0 && !droppingOverlong) {
    const line = buffer.endsWith('\r') ? buffer.slice(0, -1) : buffer;
    buffer = '';
    const ev = handleLine(line);
    if (ev) {
      yield ev;
    }
  }
  const trailing = flushEvent();
  if (trailing) {
    yield trailing;
  }
}

/** Client for the local RMA (OpenRemote) daemon HTTP and SSE API. */
export class OpenRemoteClient {
  #baseUrl;
  #token;
  #fetch;

  /**
   * Auto-discover a local daemon and construct a connected client (Node only).
   *
   * @param {{ baseUrl?: string, token?: string, dataDir?: string, env?: Record<string, string | undefined>, fetch?: typeof globalThis.fetch }} [options]
   */
  static async connect(options = {}) {
    const discovered = await discoverDaemon(options);
    return new OpenRemoteClient({
      baseUrl: discovered.baseUrl,
      token: discovered.token ?? undefined,
      fetch: options.fetch,
    });
  }

  /**
   * @param {{ baseUrl: string, token?: string, fetch?: typeof globalThis.fetch }} options
   */
  constructor(options = {}) {
    if (!options || typeof options.baseUrl !== 'string' || !options.baseUrl.trim()) {
      throw new TypeError('OpenRemoteClient requires a non-empty baseUrl');
    }
    const fetchImpl = options.fetch ?? globalThis.fetch;
    if (typeof fetchImpl !== 'function') {
      throw new TypeError('OpenRemoteClient requires a fetch implementation');
    }
    this.#baseUrl = options.baseUrl.trim().replace(/\/+$/, '');
    this.#token = typeof options.token === 'string' && options.token.length > 0 ? options.token : null;
    this.#fetch = fetchImpl;

    this.chats = {
      list: () => this.#requestJson('GET', '/sessions'),
      create: (opts = {}) => {
        const harness = opts.app ?? opts.harness;
        if (!harness || typeof harness !== 'string') {
          throw new TypeError('chats.create requires app (or harness)');
        }
        /** @type {Record<string, unknown>} */
        const body = {
          request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
          harness,
          fast: Boolean(opts.fast),
        };
        if (opts.workspace !== undefined) body.workspace = opts.workspace;
        if (opts.model !== undefined) body.model = opts.model;
        if (opts.effort !== undefined) body.effort = opts.effort;
        if (opts.permissionMode !== undefined || opts.permission_mode !== undefined) {
          body.permission_mode = opts.permissionMode ?? opts.permission_mode;
        }
        if (opts.botId !== undefined || opts.bot_id !== undefined) {
          body.bot_id = opts.botId ?? opts.bot_id;
        }
        return this.#requestJson('POST', '/sessions', { body });
      },
      get: (id) => this.#requestJson('GET', `/sessions/${encodeSegment(id, 'chat id')}`),
      delete: (id) => this.#requestJson('DELETE', `/sessions/${encodeSegment(id, 'chat id')}`),
      send: (id, text, opts = {}) => {
        const body = {
          request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
          text: String(text ?? ''),
        };
        if (Array.isArray(opts.mentionedChats ?? opts.mentioned_chats)) {
          body.mentioned_chats = opts.mentionedChats ?? opts.mentioned_chats;
        }
        return this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/prompts`, {
          body,
        });
      },
      queue: (id, text, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/queue`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            text: String(text ?? ''),
          },
        }),
      steer: (id, text, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/steer`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            text: String(text ?? ''),
          },
        }),
      interrupt: (id, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/interrupt`, {
          body: { request_id: opts.requestId ?? opts.request_id ?? makeRequestId() },
        }),
      stop: (id, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/stop`, {
          body: { request_id: opts.requestId ?? opts.request_id ?? makeRequestId() },
        }),
      resume: (id, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/resume`, {
          body: { request_id: opts.requestId ?? opts.request_id ?? makeRequestId() },
        }),
      setSettings: (id, settings = {}, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/settings`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            ...settings,
          },
        }),
      rename: (id, title, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/title`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            title: String(title ?? ''),
          },
        }),
      fork: (id, opts = {}) => {
        const beforeMessageId = opts.beforeMessageId ?? opts.before_message_id;
        if (!beforeMessageId || typeof beforeMessageId !== 'string') {
          throw new TypeError('chats.fork requires beforeMessageId');
        }
        return this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/fork`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            before_message_id: beforeMessageId,
            exclusive: opts.exclusive ?? true,
          },
        });
      },
      snapshots: (id) =>
        this.#requestJson('GET', `/sessions/${encodeSegment(id, 'chat id')}/snapshots`),
      revert: (id, turnId, opts = {}) =>
        this.#requestJson(
          'POST',
          `/sessions/${encodeSegment(id, 'chat id')}/turns/${encodeSegment(turnId, 'turn id')}/revert`,
          {
            body: {
              request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
              mode: opts.mode ?? 'files_only',
              force: Boolean(opts.force),
            },
          },
        ),
      wake: (id) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/wake`, {
          body: {},
        }),
      recovery: (id) =>
        this.#requestJson('GET', `/sessions/${encodeSegment(id, 'chat id')}/recovery`),
      decisions: (id) =>
        this.#requestJson('GET', `/sessions/${encodeSegment(id, 'chat id')}/decisions`),
      answerDecision: (decisionId, choice, opts = {}) =>
        this.#requestJson('POST', `/decisions/${encodeSegment(decisionId, 'decision id')}/answer`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            choice,
          },
        }),
      stream: (id, opts = {}) => this.#streamChatEvents(id, opts),
    };

    this.harnesses = {
      models: (id) => this.#requestJson('GET', `/harnesses/${encodeSegment(id, 'harness id')}/models`),
      refreshCatalog: (id) =>
        this.#requestJson('POST', `/harnesses/${encodeSegment(id, 'harness id')}/catalog/refresh`, {
          body: {},
        }),
    };

    this.acp = {
      list: () => this.#requestJson('GET', '/acp/harnesses'),
      save: (harnesses) => this.#requestJson('PUT', '/acp/harnesses', { body: { harnesses } }),
    };

    this.plugins = {
      list: () => this.#requestJson('GET', '/plugins'),
      stage: (source) => this.#requestJson('POST', '/plugins/stage', { body: source }),
      installStaged: (stageId, opts = {}) =>
        this.#requestJson('POST', `/plugins/stage/${encodeSegment(stageId, 'stage id')}/install`, {
          body: opts,
        }),
      cancelStaged: (stageId) =>
        this.#requestJson('POST', `/plugins/stage/${encodeSegment(stageId, 'stage id')}/cancel`, {
          body: {},
        }),
      setEnabled: (id, enabled, opts = {}) =>
        this.#requestJson('POST', `/plugins/${encodeSegment(id, 'plugin id')}/enabled`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            enabled: Boolean(enabled),
          },
        }),
      remove: (id, opts = {}) =>
        this.#requestJson('POST', `/plugins/${encodeSegment(id, 'plugin id')}/remove`, {
          body: { request_id: opts.requestId ?? opts.request_id ?? makeRequestId() },
        }),
      getSettings: (id) =>
        this.#requestJson('GET', `/plugins/${encodeSegment(id, 'plugin id')}/settings`),
      saveSettings: (id, values) =>
        this.#requestJson('POST', `/plugins/${encodeSegment(id, 'plugin id')}/settings`, {
          body: values,
        }),
      request: (id, name, params = {}) =>
        this.#requestJson('POST', `/plugins/${encodeSegment(id, 'plugin id')}/request`, {
          body: { name: String(name ?? ''), params },
        }),
      readFile: async (id, relPath) => {
        const path = `/plugins/${encodeSegment(id, 'plugin id')}/files/${encodeFilePath(relPath)}`;
        const headers = {};
        if (this.#token) headers.Authorization = `Bearer ${this.#token}`;
        const response = await this.#fetch(`${this.#baseUrl}${path}`, { method: 'GET', headers });
        if (!response.ok) {
          throw new OpenRemoteError(`HTTP ${response.status}`, {
            status: response.status,
            method: 'GET',
            path,
          });
        }
        return response.text();
      },
    };

    this.marketplaces = {
      list: () => this.#requestJson('GET', '/marketplaces'),
      add: (spec) => this.#requestJson('POST', '/marketplaces', { body: spec }),
      catalog: () => this.#requestJson('GET', '/marketplaces/catalog'),
      refresh: (name) =>
        this.#requestJson('POST', `/marketplaces/${encodeSegment(name, 'marketplace name')}/refresh`, {
          body: {},
        }),
      setEnabled: (name, enabled) =>
        this.#requestJson('POST', `/marketplaces/${encodeSegment(name, 'marketplace name')}/enabled`, {
          body: { enabled: Boolean(enabled) },
        }),
      remove: (name) =>
        this.#requestJson('POST', `/marketplaces/${encodeSegment(name, 'marketplace name')}/remove`, {
          body: {},
        }),
    };

    this.mcpServers = {
      list: () => this.#requestJson('GET', '/mcp-servers'),
      add: (server) => this.#requestJson('POST', '/mcp-servers', { body: server }),
      remove: (id) => this.#requestJson('DELETE', `/mcp-servers/${encodeSegment(id, 'mcp server id')}`),
      setEnabled: (id, enabled) =>
        this.#requestJson('POST', `/mcp-servers/${encodeSegment(id, 'mcp server id')}/enabled`, {
          body: { enabled: Boolean(enabled) },
        }),
      setKey: (id, key, value) =>
        this.#requestJson('POST', `/mcp-servers/${encodeSegment(id, 'mcp server id')}/key`, {
          body: { key, value },
        }),
    };

    this.automations = {
      list: () => this.#requestJson('GET', '/automations'),
      create: (rule) => this.#requestJson('POST', '/automations', { body: rule }),
      remove: (id) => this.#requestJson('DELETE', `/automations/${encodeSegment(id, 'automation id')}`),
      setEnabled: (id, enabled, opts = {}) =>
        this.#requestJson('POST', `/automations/${encodeSegment(id, 'automation id')}/enabled`, {
          body: {
            request_id: opts.requestId ?? opts.request_id ?? makeRequestId(),
            enabled: Boolean(enabled),
          },
        }),
      run: (id, opts = {}) =>
        this.#requestJson('POST', `/automations/${encodeSegment(id, 'automation id')}/run`, {
          body: { request_id: opts.requestId ?? opts.request_id ?? makeRequestId() },
        }),
      triggerWebhook: (hookId, key, payload = {}) =>
        this.#requestJson(
          'POST',
          `/hooks/${encodeSegment(hookId, 'webhook id')}?key=${encodeURIComponent(String(key ?? ''))}`,
          {
            auth: false,
            body: payload,
            headers: key ? { 'X-OpenRemote-Webhook-Key': String(key) } : undefined,
          },
        ),
    };

    this.projects = {
      list: () => this.#requestJson('GET', '/projects'),
      create: (project) => this.#requestJson('POST', '/projects', { body: project }),
      remove: (id) => this.#requestJson('DELETE', `/projects/${encodeSegment(id, 'project id')}`),
    };

    this.skills = {
      list: () => this.#requestJson('GET', '/skills'),
      toggle: (name, enabled) =>
        this.#requestJson('POST', '/skills/toggle', { body: { name, enabled: Boolean(enabled) } }),
    };

    this.modelEndpoints = {
      list: () => this.#requestJson('GET', '/model-endpoints'),
      create: (endpoint) => this.#requestJson('POST', '/model-endpoints', { body: endpoint }),
      remove: (id) =>
        this.#requestJson('DELETE', `/model-endpoints/${encodeSegment(id, 'model endpoint id')}`),
      setEnabled: (id, enabled) =>
        this.#requestJson('POST', `/model-endpoints/${encodeSegment(id, 'model endpoint id')}/enabled`, {
          body: { enabled: Boolean(enabled) },
        }),
      setDefault: (spec) => this.#requestJson('POST', '/model-endpoints/default', { body: spec }),
      models: (id) =>
        this.#requestJson('GET', `/model-endpoints/${encodeSegment(id, 'model endpoint id')}/models`),
    };

    this.machines = {
      list: () => this.#requestJson('GET', '/machines'),
      get: (id) => this.#requestJson('GET', `/machines/${encodeSegment(id, 'machine id')}`),
      create: (machine) => this.#requestJson('POST', '/machines', { body: machine }),
      remove: (id) => this.#requestJson('DELETE', `/machines/${encodeSegment(id, 'machine id')}`),
    };

    this.bots = {
      list: (opts = {}) =>
        this.#requestJson('GET', opts.include ? `/bots?include=${encodeURIComponent(opts.include)}` : '/bots'),
      templates: () => this.#requestJson('GET', '/bots/templates'),
      get: (id) => this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}`),
      create: (bot) => this.#requestJson('POST', '/bots', { body: bot }),
      update: (id, patch) =>
        this.#requestJson('PATCH', `/bots/${encodeSegment(id, 'bot id')}`, { body: patch }),
      remove: (id) => this.#requestJson('DELETE', `/bots/${encodeSegment(id, 'bot id')}`),
      getSoul: (id) => this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}/soul`),
      setSoul: (id, content) =>
        this.#requestJson('PUT', `/bots/${encodeSegment(id, 'bot id')}/soul`, {
          body: { content: String(content ?? '') },
        }),
      getMemory: (id) => this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}/memory`),
      setMemory: (id, content) =>
        this.#requestJson('PUT', `/bots/${encodeSegment(id, 'bot id')}/memory`, {
          body: { content: String(content ?? '') },
        }),
      memoryHistory: (id) =>
        this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}/memory/history`),
      undoMemory: (id, snapshotId) =>
        this.#requestJson('POST', `/bots/${encodeSegment(id, 'bot id')}/memory/undo`, {
          body: snapshotId ? { snapshot_id: snapshotId } : {},
        }),
      getAcl: (id) => this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}/acl`),
      setAcl: (id, acl) =>
        this.#requestJson('PUT', `/bots/${encodeSegment(id, 'bot id')}/acl`, { body: acl }),
      checkAcl: (id, req) =>
        this.#requestJson('POST', `/bots/${encodeSegment(id, 'bot id')}/acl/check`, { body: req }),
      getConnectors: (id) =>
        this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}/connectors`),
      setConnectors: (id, connectors) =>
        this.#requestJson('PUT', `/bots/${encodeSegment(id, 'bot id')}/connectors`, {
          body: connectors,
        }),
      checkGuard: (id, req) =>
        this.#requestJson('POST', `/bots/${encodeSegment(id, 'bot id')}/guard/check`, {
          body: req,
        }),
      activity: (id, opts = {}) => {
        const q = opts.limit ? `?limit=${encodeURIComponent(String(opts.limit))}` : '';
        return this.#requestJson('GET', `/bots/${encodeSegment(id, 'bot id')}/activity${q}`);
      },
      import: (opts) => this.#requestJson('POST', '/bots/import', { body: opts }),
    };

    this.pairing = {
      phones: () => this.#requestJson('GET', '/pairing/phones'),
      mintCode: () => this.#requestJson('POST', '/pairing/code', { body: {} }),
      mintWorkspaceCode: () => this.#requestJson('POST', '/pairing/workspace-code', { body: {} }),
      cancel: () => this.#requestJson('POST', '/pairing/cancel', { body: {} }),
      revoke: (phoneId) =>
        this.#requestJson('POST', `/pairing/phones/${encodeSegment(phoneId, 'phone id')}/revoke`, {
          body: {},
        }),
    };

    this.receipts = {
      get: (requestId) =>
        this.#requestJson('GET', `/receipts/${encodeSegment(requestId, 'request id')}`),
    };
  }

  /** Loopback liveness probe (`GET /healthz`). Does not send the bearer token. */
  health() {
    return this.#requestJson('GET', '/healthz', { auth: false });
  }

  /** Fetch the daemon's OpenAPI 3.1.0 document (`GET /openapi.json`, Bearer auth). */
  openapi() {
    return this.#requestJson('GET', '/openapi.json');
  }

  /** Fetch daemon version and probed App capabilities (`GET /capabilities`). */
  capabilities() {
    return this.#requestJson('GET', '/capabilities');
  }

  /**
   * Call any daemon HTTP route directly (useful for newly added endpoints).
   *
   * @param {string} method
   * @param {string} path
   * @param {{ body?: unknown, auth?: boolean, headers?: Record<string, string>, signal?: AbortSignal }} [opts]
   */
  request(method, path, opts = {}) {
    const normalized = path.startsWith('/') ? path : `/${path}`;
    return this.#requestJson(method.toUpperCase(), normalized, opts);
  }

  /**
   * @param {string} method
   * @param {string} path
   * @param {{ body?: unknown, auth?: boolean, headers?: Record<string, string>, signal?: AbortSignal }} [opts]
   */
  async #requestJson(method, path, opts = {}) {
    const auth = opts.auth ?? true;
    /** @type {Record<string, string>} */
    const headers = { Accept: 'application/json', ...(opts.headers ?? {}) };
    if (auth && this.#token) {
      headers.Authorization = `Bearer ${this.#token}`;
    }
    /** @type {RequestInit} */
    const init = { method, headers, signal: opts.signal };
    if (opts.body !== undefined) {
      headers['Content-Type'] = 'application/json';
      init.body = JSON.stringify(opts.body);
    }

    const response = await this.#fetch(`${this.#baseUrl}${path}`, init);
    const rawText = await response.text();
    let parsed = null;
    if (rawText.length > 0) {
      try {
        parsed = JSON.parse(rawText);
      } catch {
        parsed = null;
      }
    }
    if (!response.ok) {
      const message =
        (parsed && typeof parsed === 'object' && (parsed.error || parsed.message)) ||
        rawText.trim() ||
        `HTTP ${response.status}`;
      const code = parsed && typeof parsed === 'object' && typeof parsed.code === 'string'
        ? parsed.code
        : null;
      throw new OpenRemoteError(String(message), {
        status: response.status,
        method,
        path,
        code,
        body: parsed ?? rawText,
      });
    }
    return parsed;
  }

  /**
   * @param {string} id
   * @param {{ after?: number, signal?: AbortSignal }} [opts]
   */
  async *#streamChatEvents(id, opts = {}) {
    let path = `/sessions/${encodeSegment(id, 'chat id')}/events`;
    if (opts.after !== undefined && opts.after !== null) {
      if (!Number.isInteger(opts.after) || opts.after < 0) {
        throw new TypeError('after cursor must be a non-negative integer');
      }
      path += `?after=${opts.after}`;
    }
    /** @type {Record<string, string>} */
    const headers = { Accept: 'text/event-stream' };
    if (this.#token) {
      headers.Authorization = `Bearer ${this.#token}`;
    }
    const response = await this.#fetch(`${this.#baseUrl}${path}`, {
      method: 'GET',
      headers,
      signal: opts.signal,
    });
    if (!response.ok) {
      const rawText = await response.text();
      let parsed = null;
      try {
        parsed = JSON.parse(rawText);
      } catch {
        parsed = null;
      }
      const message =
        (parsed && typeof parsed === 'object' && (parsed.error || parsed.message)) ||
        rawText.trim() ||
        `HTTP ${response.status}`;
      throw new OpenRemoteError(String(message), {
        status: response.status,
        method: 'GET',
        path,
        body: parsed ?? rawText,
      });
    }
    if (!response.body) {
      return;
    }
    yield* parseSseStream(response.body, { signal: opts.signal });
  }
}

export const RmaClient = OpenRemoteClient;
