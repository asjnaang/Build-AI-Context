import assert from "node:assert/strict";
import { chmodSync, existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import type { ChildProcess } from "node:child_process";
import { createHash } from "node:crypto";
import path from "node:path";
import test, { type TestContext } from "node:test";
import { PROTOCOL_VERSION } from "../../protocol/generated/protocol.ts";
import { Engine, EngineError, EngineStopped, MessageReader, REQUEST_CANCELED } from "../src/engine.ts";
import { engineKey, installEngine } from "../src/engineBinary.ts";
import { WorkspaceSession } from "../src/session.ts";
import { engineProgram, files, scanDefaults, tempWorkspace, workspaces } from "./support.ts";

const posixOnly = { skip: process.platform === "win32" ? "uses a script as the engine" : false };

/** An engine script that answers initialize and then runs `onRequest(message, reply)`. */
function fakeEngine(t: TestContext, onRequest: string): string {
  const program = path.join(tempWorkspace(t, { "engine.cjs": "" }), "engine.cjs");
  writeFileSync(program, `#!${process.execPath}
let input = Buffer.alloc(0);
const send = (message) => { const body = JSON.stringify({ jsonrpc: "2.0", ...message });
  process.stdout.write("Content-Length: " + Buffer.byteLength(body) + "\\r\\n\\r\\n" + body); };
const onRequest = (message, reply) => { ${onRequest} };
process.stdin.on("data", (chunk) => {
  input = Buffer.concat([input, chunk]);
  for (;;) {
    const end = input.indexOf("\\r\\n\\r\\n");
    if (end < 0) return;
    const length = Number(/: *(\\d+)/.exec(input.toString("latin1", 0, end))[1]);
    if (input.length < end + 4 + length) return;
    const message = JSON.parse(input.toString("utf8", end + 4, end + 4 + length));
    input = input.subarray(end + 4 + length);
    const reply = (result) => send({ id: message.id, result });
    if (message.method === "exit") process.exit(0);
    if (message.method === "initialize") reply({ protocol: ${PROTOCOL_VERSION}, engine: "fake", capabilities: [] });
    else onRequest(message, reply);
  }
});
`);
  chmodSync(program, 0o755);
  return program;
}

test("messages arrive whole however the bytes are cut", () => {
  const messages = [{ id: 1, text: "ünï\r\n\r\n" }, { id: 2 }, { id: 3, text: "x".repeat(5000) }];
  const bytes = Buffer.concat(messages.map((message) => {
    const body = Buffer.from(JSON.stringify(message));
    return Buffer.concat([Buffer.from(`Content-Length: ${body.length}\r\n\r\n`), body]);
  }));
  for (const size of [1, 7, 64, bytes.length]) {
    const got: unknown[] = [];
    const reader = new MessageReader((message) => got.push(message));
    for (let at = 0; at < bytes.length; at += size) reader.push(bytes.subarray(at, at + size));
    assert.deepEqual(got, messages, `chunks of ${size}`);
  }
});

for (const idle of [false, true]) test(`an engine that crashes ${idle ? "while idle" : "with a request open"} is started again once and gets the filters back`, async (t) => {
  const starts: string[] = [];
  const engine = new Engine({ binary: () => (starts.push("start"), engineProgram()), client: "test 0" });
  t.after(() => engine.dispose());
  const session = new WorkspaceSession(engine, path.join(workspaces, "small-py"));
  await session.open(scanDefaults);
  await session.applyFilters({ filename: "util" });
  const crash = async () => {
    const { child } = engine as unknown as { child: ChildProcess };
    const gone = new Promise((resolve) => child.once("exit", resolve));
    child.kill("SIGKILL");
    if (idle) await gone;
  };
  await crash();
  await session.setSearch("src");
  assert.deepEqual(files(session, true), ["src/util.py"]);
  assert.equal(starts.length, 2);
  // A second crash before the next scan is reported; a new scan recovers.
  await crash();
  await assert.rejects(session.setSearch(""), idle ? /no session/ : EngineStopped);
  await session.open(scanDefaults);
  assert.deepEqual(files(session, true), ["src/util.py"]);
});

test("an engine that stops answering is stopped, while a slow one is left alone", posixOnly, async (t) => {
  const timing = { client: "test 0", pingEveryMs: 50, pingTimeoutMs: 1000 };
  const hung = new Engine({ binary: () => fakeEngine(t, ""), ...timing });
  t.after(() => hung.dispose());
  await assert.rejects(hung.request("work", {}), EngineStopped);
  const slow = new Engine({
    binary: () => fakeEngine(t, `if (message.method === "ping") reply({}); else setTimeout(() => reply("done"), 1500);`),
    ...timing,
  });
  t.after(() => slow.dispose());
  assert.equal(await slow.request("work", {}), "done");
});

test("canceling a request tells the engine which one", posixOnly, async (t) => {
  const engine = new Engine({
    binary: () => fakeEngine(t, `
      if (message.method === "$/cancelRequest") send({ id: message.params.id, error: { code: ${REQUEST_CANCELED}, message: "canceled" } });`),
    client: "test 0",
  });
  t.after(() => engine.dispose());
  const listeners: Array<() => void> = [];
  const cancel = {
    isCancellationRequested: false,
    onCancellationRequested: (listener: () => void) => (listeners.push(listener), { dispose() {} }),
  };
  const request = engine.request("work", {}, { cancel });
  while (!listeners.length) await new Promise((resolve) => setTimeout(resolve, 10));
  listeners.forEach((listener) => listener());
  await assert.rejects(request, (error: unknown) => error instanceof EngineError && error.code === REQUEST_CANCELED);
});

test("an engine that speaks another protocol is refused", posixOnly, async (t) => {
  const program = fakeEngine(t, "");
  writeFileSync(program, readFileSync(program, "utf8").replace(
    /reply\(\{ protocol.*\}\);/,
    'send({ id: message.id, error: { code: -32001, message: "plugin and engine versions differ" } });',
  ));
  const engine = new Engine({ binary: () => program, client: "test 0" });
  t.after(() => engine.dispose());
  await assert.rejects(engine.request("work", {}), /versions differ/);
});

test("the packaged engine is checked, copied per version and made executable", (t) => {
  const key = engineKey();
  const name = key.startsWith("windows-") ? "baic.exe" : "baic";
  const sum = createHash("sha256").update("engine 1").digest("hex");
  const root = tempWorkspace(t, { [`ext/bin/${key}/${name}`]: "engine 1", "ext/bin/SHA256SUMS": `${sum}  ${key}/${name}\n` });
  const [ext, storage] = [path.join(root, "ext"), path.join(root, "storage")];
  chmodSync(path.join(ext, "bin", key, name), 0o644);
  const first = installEngine(ext, storage, "1.0.0");
  assert.equal(readFileSync(first, "utf8"), "engine 1");
  if (process.platform !== "win32") assert.equal(statSync(first).mode & 0o111, 0o111);
  // A changed copy is replaced, and an update drops the old version's copy.
  writeFileSync(first, "changed");
  assert.equal(readFileSync(installEngine(ext, storage, "1.0.0"), "utf8"), "engine 1");
  const second = installEngine(ext, storage, "2.0.0");
  assert.ok(existsSync(second) && !existsSync(first));
  writeFileSync(path.join(ext, "bin", key, name), "tampered");
  assert.throws(() => installEngine(ext, storage, "2.0.0"), /damaged/);
  assert.throws(() => installEngine(ext, storage, "2.0.0", "plan9-x64"), /does not support this platform yet \(plan9-x64\)/);
});
