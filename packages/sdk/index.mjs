/**
 * Zero-dependency client for the OpenRemote daemon HTTP and SSE API.
 *
 * Uses the daemon's real loopback routes (no `/api/` prefix) with Bearer auth
 * kept private inside the client instance so serialization or logging never
 * leaks the token.
 */

const MAX_SSE_LINE_CHARS = 1024 * 1024;

/** Structured error thrown when the OpenRemote daemon returns a non-2xx reply. */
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

/** Client for the local OpenRemote daemon HTTP and SSE API. */
export class OpenRemoteClient {
  #baseUrl;
  #token;
  #fetch;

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
        return this.#requestJson('POST', '/sessions', { body });
      },
      get: (id) => this.#requestJson('GET', `/sessions/${encodeSegment(id, 'chat id')}`),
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
      stop: (id, opts = {}) =>
        this.#requestJson('POST', `/sessions/${encodeSegment(id, 'chat id')}/stop`, {
          body: { request_id: opts.requestId ?? opts.request_id ?? makeRequestId() },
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
      stream: (id, opts = {}) => this.#streamChatEvents(id, opts),
    };

    this.machines = {
      list: () => this.#requestJson('GET', '/machines'),
      get: (id) => this.#requestJson('GET', `/machines/${encodeSegment(id, 'machine id')}`),
    };

    this.bots = {
      list: () => this.#requestJson('GET', '/bots'),
      templates: () => this.#requestJson('GET', '/bots/templates'),
    };
  }

  /** Loopback liveness probe (`GET /healthz`). Does not send the bearer token. */
  health() {
    return this.#requestJson('GET', '/healthz', { auth: false });
  }

  /** Fetch the daemon's OpenAPI 3.1.0 document (`GET /openapi.json`). */
  openapi() {
    return this.#requestJson('GET', '/openapi.json', { auth: false });
  }

  /** Fetch daemon version and probed App capabilities (`GET /capabilities`). */
  capabilities() {
    return this.#requestJson('GET', '/capabilities');
  }

  /**
   * @param {string} method
   * @param {string} path
   * @param {{ body?: unknown, auth?: boolean, signal?: AbortSignal }} [opts]
   */
  async #requestJson(method, path, opts = {}) {
    const auth = opts.auth ?? true;
    /** @type {Record<string, string>} */
    const headers = { Accept: 'application/json' };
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
