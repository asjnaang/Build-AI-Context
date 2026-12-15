import assert from "node:assert/strict";
import test from "node:test";
import { findLegacyExtension, legacyConflictMessage } from "../src/legacy.ts";

test("an installed earlier extension ID is reported with an uninstall instruction", () => {
  const id = findLegacyExtension((x) => x === "asjnaang.build-ai-context");
  assert.equal(id, "asjnaang.build-ai-context");
  assert.match(legacyConflictMessage(id!), /asjnaang\.build-ai-context.*Uninstall it, then reload/);
});

test("no conflict when only this extension is installed", () => {
  assert.equal(findLegacyExtension((x) => x === "asjnaang.baic"), undefined);
});
