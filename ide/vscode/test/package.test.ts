import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { denyUntrustedWrite } from "../src/trust.ts";

const pkg = JSON.parse(
  readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "package.json"), "utf8"),
) as {
  publisher: string;
  displayName: string;
  description: string;
  keywords: string[];
  author: { name: string; email: string };
  capabilities?: { untrustedWorkspaces?: { supported?: unknown }; virtualWorkspaces?: { supported?: unknown } };
  contributes?: {
    configuration?: { properties?: Record<string, { type?: string; default?: unknown; description?: string }> };
    commands?: Array<{ command: string; enablement?: string }>;
    menus?: Record<string, Array<{ command: string; when?: string }>>;
    views?: Record<string, Array<{ id: string; name?: string; type?: string; visibility?: string }>>;
    viewsContainers?: { activitybar?: Array<{ title?: string }> };
    viewsWelcome?: Array<{ view: string; contents: string }>;
    walkthroughs?: unknown;
  };
};

test("both IDE packages use the same publisher identity and branded artwork", () => {
  const read = (relative: string) => readFileSync(new URL(relative, import.meta.url), "utf8");
  const vendor = read("../../intellij/plugin/src/main/resources/META-INF/plugin.xml");
  const gradle = read("../../intellij/plugin/build.gradle.kts");
  assert.equal(pkg.author.name, "Build AI Context");
  assert.equal(pkg.displayName, "Build AI Context (baic)");
  assert.ok(pkg.description?.includes("baic"));
  assert.ok(pkg.description?.includes("build-ai-context"));
  assert.ok(pkg.keywords?.includes("baic"));
  assert.ok(pkg.keywords?.includes("build-ai-context"));
  assert.match(vendor, /<name>Build AI Context \(baic\)<\/name>/);
  assert.match(vendor, /<toolWindow id="Build AI Context"/);
  assert.ok(vendor.includes("build-ai-context"));
  assert.equal(pkg.author.email, undefined);
  assert.doesNotMatch(vendor, /<vendor[^>]*\bemail\s*=/);
  assert.ok(vendor.includes(`>${pkg.author.name}</vendor>`));
  assert.ok(gradle.includes(`name = "${pkg.author.name}"`));
  assert.doesNotMatch(gradle, /\bemail\s*=/);

  const removeSize = (svg: string) => svg.replace(/ width="\d+" height="\d+" viewBox=/, " viewBox=");
  const logo = removeSize(read("../media/icon-color.svg"));
  for (const name of ["pluginIcon.svg", "pluginIcon_dark.svg"]) {
    assert.equal(removeSize(read(`../../intellij/plugin/src/main/resources/META-INF/${name}`)), logo);
  }
  const mark = removeSize(read("../media/icon.svg"));
  for (const [name, stroke] of [["baic.svg", "#6C707E"], ["baic_dark.svg", "#A8ADBD"]]) {
    const icon = read(`../../intellij/plugin/src/main/resources/icons/${name}`);
    assert.equal(removeSize(icon).replaceAll(stroke, "currentColor"), mark);
  }
});

test("restricted mode and virtual workspaces cannot write", () => {
  assert.equal(pkg.capabilities?.virtualWorkspaces?.supported, false);
  assert.equal(pkg.capabilities?.untrustedWorkspaces?.supported, false);
  assert.equal(denyUntrustedWrite(false), "Trust this workspace to write files.");
  assert.equal(denyUntrustedWrite(true), undefined);
});

test("write commands require a trusted workspace", () => {
  const writeCommands = ["baic.scan", "baic.export", "baic.generateFiletree", "baic.generateGraph"];
  const commands = pkg.contributes?.commands ?? [];
  for (const id of writeCommands) {
    const cmd = commands.find((c) => c.command === id);
    assert.ok(cmd, id);
    assert.ok(cmd?.enablement?.includes("isWorkspaceTrusted"), `${id} enablement`);
  }
  const menus = Object.values(pkg.contributes?.menus ?? {}).flat();
  for (const item of menus.filter((m) => writeCommands.includes(m.command))) {
    assert.ok(item.when?.includes("isWorkspaceTrusted"), `${item.command} menu when`);
  }
});

test("filter commands include filename, paths, and setting toggles", () => {
  const ids = new Set((pkg.contributes?.commands ?? []).map((c) => c.command));
  for (const id of [
    "baic.searchFiles",
    "baic.chooseFormat",
    "baic.selectSearchResults",
    "baic.setNameFilter",
    "baic.setPathFilter",
    "baic.toggleSecrets",
    "baic.toggleOverview",
    "baic.cycleGraph",
  ]) {
    assert.ok(ids.has(id), id);
  }
});

test("ignored paths setting documents additive CLI --all --paths behavior", () => {
  const setting = pkg.contributes?.configuration?.properties?.["baic.forceIgnoredPaths"];
  assert.equal(setting?.type, "string");
  assert.equal(setting?.default, "");
  assert.match(setting?.description ?? "", /--all --paths/);
});

test("AI Context is a single export-first panel, not three tree views", () => {
  const views = pkg.contributes?.views?.baic ?? [];
  assert.equal(views.length, 1);
  assert.equal(views[0]?.id, "baic.panel");
  assert.equal(views[0]?.name, "Build AI Context");
  assert.equal(pkg.contributes?.viewsContainers?.activitybar?.[0]?.title, "Build AI Context");
  assert.equal(views[0]?.type, "webview");
  const ids = new Set((pkg.contributes?.commands ?? []).map((c) => c.command));
  assert.ok(ids.has("baic.export"));
  assert.ok(ids.has("baic.restore"));
  const walkthrough = JSON.stringify(pkg.contributes?.walkthroughs ?? []);
  assert.equal(/Scan And Select/i.test(walkthrough), false);
  const menu = pkg.contributes?.menus?.["view/title"] ?? [];
  assert.ok(menu.some((item) => item.command === "baic.export" && item.when?.includes("baic.panel")));
});

test("binary policy setting matches CLI --binary-policy choices", () => {
  const setting = pkg.contributes?.configuration?.properties?.["baic.binaryPolicy"] as
    | { type?: string; default?: unknown; enum?: string[] }
    | undefined;
  assert.equal(setting?.type, "string");
  assert.equal(setting?.default, "include");
  assert.deepEqual(setting?.enum, ["include", "skip", "compressed-only"]);
});
