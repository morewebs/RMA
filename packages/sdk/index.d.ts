export interface OpenRemoteClientOptions {
  baseUrl: string;
  token?: string;
  fetch?: typeof globalThis.fetch;
}

export interface HealthResponse {
  ok: boolean;
}

export interface Session {
  id: string;
  harness: string;
  status: 'starting' | 'working' | 'waiting' | 'idle' | 'stopped' | 'failed';
  title?: string | null;
  workspace?: string | null;
  model?: string | null;
  effort?: string | null;
  permission_mode?: string | null;
  harness_session_ref?: string | null;
  [key: string]: unknown;
}

export interface CreateChatOptions {
  app?: string;
  harness?: string;
  workspace?: string | null;
  model?: string | null;
  effort?: string | null;
  permissionMode?: string | null;
  permission_mode?: string | null;
  fast?: boolean;
  requestId?: string;
  request_id?: string;
}

export interface SendChatOptions {
  mentionedChats?: string[];
  mentioned_chats?: string[];
  requestId?: string;
  request_id?: string;
}

export interface StopChatOptions {
  requestId?: string;
  request_id?: string;
}

export interface ForkChatOptions {
  beforeMessageId?: string;
  before_message_id?: string;
  exclusive?: boolean;
  requestId?: string;
  request_id?: string;
}

export interface TurnSnapshot {
  turn_id: string;
  pre_turn_tree_sha: string;
  post_turn_tree_sha?: string | null;
  created_at?: number;
}

export interface RevertTurnOptions {
  mode?: 'files_only' | 'files_and_rewind';
  force?: boolean;
  requestId?: string;
  request_id?: string;
}

export interface WakeResponse {
  session_id: string;
  state: 'running' | 'busy' | 'waking' | 'sleeping';
  resume_id?: string | null;
}

export interface RecoveryPreflight {
  status: 'ready' | 'empty' | 'missing' | 'unavailable';
  action: 'retry_resume' | 'fork_fresh';
  truncated_tail?: boolean;
}

export interface StreamChatOptions {
  after?: number;
  signal?: AbortSignal;
}

export interface SseEvent<T = unknown> {
  id: string | null;
  event: string | null;
  rawData: string;
  data: T;
}

export interface MachineView {
  id: string;
  name: string;
  status: string;
  [key: string]: unknown;
}

export interface BotSummary {
  id: string;
  name: string;
  harness_id: string;
  handle?: string | null;
  memory_mode?: 'openremote' | 'harness_native';
  enabled?: boolean;
  [key: string]: unknown;
}

export interface BotTemplate {
  id: string;
  name: string;
  description: string;
  category?: string;
  [key: string]: unknown;
}

export class OpenRemoteError extends Error {
  readonly status: number;
  readonly method: string;
  readonly path: string;
  readonly code: string | null;
  readonly body: unknown;

  constructor(
    message: string,
    detail: {
      status: number;
      method: string;
      path: string;
      code?: string | null;
      body?: unknown;
    },
  );
}

export function parseSseStream<T = unknown>(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array | string>,
  options?: { signal?: AbortSignal },
): AsyncGenerator<SseEvent<T>, void, void>;

export class OpenRemoteClient {
  readonly chats: {
    list(): Promise<Session[]>;
    create(options: CreateChatOptions): Promise<Session>;
    get(id: string): Promise<Session>;
    send(id: string, text: string, options?: SendChatOptions): Promise<Record<string, unknown>>;
    stop(id: string, options?: StopChatOptions): Promise<Session>;
    fork(id: string, options: ForkChatOptions): Promise<Session>;
    snapshots(id: string): Promise<TurnSnapshot[]>;
    revert(
      id: string,
      turnId: string,
      options?: RevertTurnOptions,
    ): Promise<Record<string, unknown>>;
    wake(id: string): Promise<WakeResponse>;
    recovery(id: string): Promise<RecoveryPreflight>;
    stream<T = unknown>(
      id: string,
      options?: StreamChatOptions,
    ): AsyncGenerator<SseEvent<T>, void, void>;
  };

  readonly machines: {
    list(): Promise<MachineView[]>;
    get(id: string): Promise<MachineView>;
  };

  readonly bots: {
    list(): Promise<BotSummary[]>;
    templates(): Promise<BotTemplate[]>;
  };

  constructor(options: OpenRemoteClientOptions);
  health(): Promise<HealthResponse>;
  openapi(): Promise<Record<string, unknown>>;
  capabilities(): Promise<Record<string, unknown>>;
}
