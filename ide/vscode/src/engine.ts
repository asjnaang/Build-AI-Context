import { spawn, type ChildProcess } from "node:child_process";
import { PROTOCOL_VERSION, type InitializeResult, type ProgressParams } from "../../protocol/generated/protocol.ts";

export const REQUEST_CANCELED = -32800;
/** The engine has no session for the folder: it was started again, or it dropped the session after a fault. */
export const NO_SESSION = -32003;

/** The engine refused or could not finish a request; the message is meant for the user. */
export class EngineError extends Error {
  constructor(message: string, readonly code: number) {
    super(message);
  }
}

/** The engine stopped, or stopped answering, before it replied. */
export class EngineStopped extends Error {}

export interface CancelSource {
  isCancellationRequested: boolean;
  onCancellationRequested(listener: () => void): { dispose(): void };
}

export interface RequestOptions {
  cancel?: CancelSource;
  onProgress?: (message: string) => void;
}

interface Pending {
  method: string;
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
  onProgress?: (message: string) => void;
}

/** Splits the engine's output into JSON-RPC messages framed with Content-Length headers. */
export class MessageReader {
  private buffer = Buffer.alloc(0);
  private chunks: Buffer[] = [];
  private waiting = 0;

  constructor(private readonly onMessage: (message: any) => void) {}

  push(chunk: Buffer): void {
    this.chunks.push(chunk);
    this.waiting -= chunk.length;
    if (this.waiting > 0) return; // the body is still arriving
    this.buffer = Buffer.concat([this.buffer, ...this.chunks]);
    this.chunks = [];
    for (;;) {
      const end = this.buffer.indexOf("\r\n\r\n");
      if (end < 0) return;
      const length = Number(/content-length: *(\d+)/i.exec(this.buffer.toString("latin1", 0, end))?.[1]);
      if (!Number.isInteger(length)) throw new Error("the engine sent a message without a length");
      const start = end + 4;
      this.waiting = start + length - this.buffer.length;
      if (this.waiting > 0) return;
      const body = this.buffer.toString("utf8", start, start + length);
      this.buffer = this.buffer.subarray(start + length);
      this.waiting = 0;
      this.onMessage(JSON.parse(body));
    }
  }
}

export interface EngineOptions {
  /** Returns the program to start; called for every start. */
  binary: () => string;
  /** Client name and version, for the engine's logs. */
  client: string;
  log?: (line: string) => void;
  /** How often a busy engine is pinged, and how long an answer may take before it counts as hung. */
  pingEveryMs?: number;
  pingTimeoutMs?: number;
}

/** One `baic serve` process. It starts on the first request, and again on the next one after it stopped. */
export class Engine {
  private child?: ChildProcess;
  private ready?: Promise<void>;
  private pending = new Map<number, Pending>();
  private nextId = 1;
  private watchdog?: NodeJS.Timeout;
  private disposed = false;

  constructor(private readonly options: EngineOptions) {}

  async request<T>(method: string, params: unknown, options: RequestOptions = {}): Promise<T> {
    if (this.disposed) throw new EngineStopped("The engine was shut down.");
    if (options.cancel?.isCancellationRequested) throw new EngineError("Canceled.", REQUEST_CANCELED);
    this.ready ??= this.start();
    await this.ready;
    return this.send<T>(method, params, options);
  }

  /** Ask the engine to leave; it is killed when it does not within two seconds. */
  dispose(): void {
    this.disposed = true;
    const child = this.child;
    if (!child) return;
    const timer = setTimeout(() => child.kill("SIGKILL"), 2000);
    timer.unref();
    child.once("exit", () => clearTimeout(timer));
    this.write({ jsonrpc: "2.0", method: "exit" });
    child.stdin?.end();
  }

  private async start(): Promise<void> {
    let child: ChildProcess;
    try {
      child = spawn(this.options.binary(), ["serve"], { stdio: ["pipe", "pipe", "pipe"], windowsHide: true });
    } catch (error) {
      this.ready = undefined;
      throw error;
    }
    this.child = child;
    const stopped = (reason: string) => this.stopped(child, reason);
    const reader = new MessageReader((message) => this.receive(message));
    child.stdout!.on("data", (chunk: Buffer) => {
      if (this.child !== child) return;
      try {
        reader.push(chunk);
      } catch (error) {
        stopped(String(error));
        child.kill("SIGKILL");
      }
    });
    child.stderr!.on("data", (chunk: Buffer) => this.options.log?.(chunk.toString("utf8").trimEnd()));
    child.stdin!.on("error", () => {}); // the exit event reports it
    child.on("error", (error) =>
      stopped(`${error.message}. It could not start; security software may be blocking ${child.spawnfile}`));
    child.on("exit", (code, signal) => stopped(`exit ${signal ?? code}`));
    try {
      const result = await this.send<InitializeResult>("initialize", {
        protocol: PROTOCOL_VERSION,
        client: this.options.client,
      });
      this.options.log?.(`engine ${result.engine} started`);
    } catch (error) {
      this.stopped(child, "initialize failed");
      child.kill("SIGKILL");
      throw error;
    }
  }

  private send<T>(method: string, params: unknown, options: RequestOptions = {}): Promise<T> {
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      const canceling = options.cancel?.onCancellationRequested(() =>
        this.write({ jsonrpc: "2.0", method: "$/cancelRequest", params: { id } }),
      );
      const settle = <V>(done: (value: V) => void) => (value: V) => {
        canceling?.dispose();
        this.pending.delete(id);
        if (![...this.pending.values()].some((item) => item.method !== "ping")) this.stopWatching();
        done(value);
      };
      this.pending.set(id, {
        method,
        resolve: settle(resolve as (value: unknown) => void),
        reject: settle(reject),
        onProgress: options.onProgress,
      });
      this.write({ jsonrpc: "2.0", id, method, params });
      if (options.cancel?.isCancellationRequested) {
        this.write({ jsonrpc: "2.0", method: "$/cancelRequest", params: { id } });
      }
      if (method !== "ping") this.watch();
    });
  }

  private write(message: unknown): void {
    const body = Buffer.from(JSON.stringify(message), "utf8");
    this.child?.stdin?.write(Buffer.concat([Buffer.from(`Content-Length: ${body.length}\r\n\r\n`), body]));
  }

  private receive(message: any): void {
    if (message.method === "$/progress") {
      const progress = message.params as ProgressParams;
      this.pending.get(progress.id)?.onProgress?.(progress.message);
      return;
    }
    const pending = this.pending.get(message.id);
    if (!pending) return;
    if (message.error) pending.reject(new EngineError(String(message.error.message), Number(message.error.code)));
    else pending.resolve(message.result);
  }

  /** The engine answers pings even while it works, so silence means it hangs. */
  private watch(): void {
    if (this.watchdog || !this.child) return;
    const child = this.child;
    let asked = 0;
    this.watchdog = setInterval(() => {
      if (asked) {
        if (Date.now() - asked < (this.options.pingTimeoutMs ?? 15_000)) return;
        this.stopped(child, "no answer");
        child.kill("SIGKILL");
        return;
      }
      asked = Date.now();
      this.send("ping", {}).then(() => (asked = 0), () => (asked = 0));
    }, this.options.pingEveryMs ?? 5_000);
    this.watchdog.unref();
  }

  private stopWatching(): void {
    clearInterval(this.watchdog);
    this.watchdog = undefined;
  }

  private stopped(child: ChildProcess, reason: string): void {
    if (this.child !== child) return;
    this.child = undefined;
    this.ready = undefined;
    this.stopWatching();
    if (!this.disposed) this.options.log?.(`engine stopped: ${reason}`);
    for (const item of [...this.pending.values()]) {
      item.reject(new EngineStopped(`The Build AI Context engine stopped (${reason}).`));
    }
  }
}
