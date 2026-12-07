import assert from "node:assert/strict";
import { mkdtemp, writeFile, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";

const binary = process.env.LUMI_TESTER_TEST_BIN;

test("MCP executes a single testcase run without legacy UI defaults and forwards run/data", { skip: !binary, timeout: 240000 }, async () => {
  const workspace = await mkdtemp(path.join(tmpdir(), "lumi-mcp-runs-"));
  const flowPath = path.join(workspace, "case.yaml");
  await writeFile(path.join(workspace, "check.yaml"), "platform: protocol\n---\n- assertValue: {actual: '${input.flag}', equals: true}\n");
  await writeFile(flowPath, "data: {flag: true}\ncomponents:\n  A:\n    action:\n      go: {flow: check.yaml, with: {flag: '${data.flag}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
  const server = fileURLToPath(new URL("../src/server.js", import.meta.url));
  const transport = new StdioClientTransport({ command: process.execPath, args: [server], env: { ...process.env, LUMI_TESTER_BIN: binary }, stderr: "pipe" });
  let stderr = "";
  transport.stderr.on("data", chunk => { stderr += chunk.toString(); });
  const client = new Client({ name: "testcase-runs-test", version: "1.0.0" });
  try {
    await client.connect(transport, { timeout: 180000 });
    const call = async (name, args) => {
      const result = await client.callTool({ name, arguments: { workspace, path: flowPath, ...args } }, undefined, { timeout: 180000 });
      assert.ok(!result.isError, JSON.stringify(result));
      return JSON.parse(result.content[0].text);
    };
    const validated = await call("validate_yaml", { run: "main" });
    assert.equal(validated.code, 0, validated.stderr);
    const listed = await call("list_tests", {});
    assert.equal(listed.json.files[0].runs[0].name, "main");
    const result = await call("run_test", { output: path.join(workspace, "out") });
    assert.equal(result.code, 0, result.stderr);
    assert.equal(result.manifest.run, "main");
    const data = path.join(workspace, "records.json");
    await writeFile(data, '[{"flag":true},{"flag":true}]');
    const batch = await call("run_test", { run: "main", data, output: path.join(workspace, "batch") });
    assert.equal(batch.code, 0, batch.stderr);
    assert.equal(batch.manifest.records.length, 2);
    const events = await readFile(path.join(workspace, "batch", "record-1", "events.jsonl"), "utf8");
    assert.equal(JSON.parse(events.split("\n")[0]).run, "main");
    const invalid = await call("validate_yaml", { run: "missing" });
    assert.notEqual(invalid.code, 0);
  } catch (error) {
    throw new Error(`${error.message}\nServer stderr: ${stderr}`, { cause: error });
  } finally {
    await client.close();
    await rm(workspace, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 }).catch(() => {});
  }
});
