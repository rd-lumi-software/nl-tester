import assert from "node:assert/strict";
import { test } from "node:test";
import { mkdtemp, readFile, rm, cp, mkdir, symlink, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";

test("MCP discovers and serves focused authoring topics without a runtime or workspace", { timeout: 240000 }, async () => {
  const cwd = await mkdtemp(path.join(tmpdir(), "lumi-guide-"));
  const packageRoot = fileURLToPath(new URL("../", import.meta.url));
  const isolated = path.join(cwd, "package");
  await mkdir(isolated);
  await cp(path.join(packageRoot, "src"), path.join(isolated, "src"), { recursive: true });
  await cp(path.join(packageRoot, "resources"), path.join(isolated, "resources"), { recursive: true });
  await cp(path.join(packageRoot, "package.json"), path.join(isolated, "package.json"));
  await symlink(path.join(packageRoot, "node_modules"), path.join(isolated, "node_modules"), process.platform === "win32" ? "junction" : "dir");
  const server = path.join(isolated, "src", "server.js");
  const client = new Client({ name: "authoring-guide-test", version: "1" });
  const transport = new StdioClientTransport({ command: process.execPath, args: [server], cwd, env: { ...process.env, LUMI_TESTER_BIN: path.join(cwd, "missing.exe") }, stderr: "pipe" });
  let stderr = "";
  transport.stderr.on("data", chunk => { stderr += chunk.toString(); });
  try {
    await client.connect(transport, { timeout: 180000 });
    const listing = await client.listTools();
    assert.ok(listing.tools.some(tool => tool.name === "get_authoring_guide"));
    assert.equal(listing.tools.find(tool => tool.name === "get_authoring_guide").annotations.readOnlyHint, true);
    for (const topic of [undefined, "testcase", "flow", "commands", "examples"]) {
      const response = await client.callTool({ name: "get_authoring_guide", arguments: topic ? { topic } : {} });
      assert.ok(!response.isError, `${topic}: ${JSON.stringify(response)} ${stderr}`);
      const content = response.content.map(item => item.text || "").join("\n");
      assert.ok(content.length > 150);
      if (!topic) assert.match(content, /get_authoring_guide|validate_yaml/);
      if (topic === "testcase") assert.match(content, /runs/);
      if (topic === "flow") assert.match(content, /input/);
      if (topic === "commands") assert.match(content, /request|observe/);
      if (topic === "examples") assert.match(content, /case\.yaml/);
    }
    const invalid = await client.callTool({ name: "get_authoring_guide", arguments: { topic: "../../secret" } });
    assert.ok(invalid.isError);
    assert.deepEqual(await readdir(cwd), ["package"]);
  } finally {
    await client.close();
    await rm(cwd, { recursive: true, force: true, maxRetries: 5 }).catch(() => {});
  }
});

test("the npm package ships a guide identical to the installed skill reference", async () => {
  const root = fileURLToPath(new URL("../../", import.meta.url));
  const canonical = await readFile(path.join(root, "lumi-tester/ai/codex-skill/lumi-tester-agent/references/authoring-guide.md"), "utf8");
  const bundled = await readFile(path.join(root, "lumi-tester-mcp/resources/authoring-guide.md"), "utf8");
  assert.equal(bundled, canonical);
  const pkg = JSON.parse(await readFile(path.join(root, "lumi-tester-mcp/package.json"), "utf8"));
  assert.ok(pkg.files.includes("resources/"));
});
