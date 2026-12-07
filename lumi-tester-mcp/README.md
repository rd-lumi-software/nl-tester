# lumi-tester-mcp

MCP server for AI agents that write, run, and debug Lumi Tester YAML flows.

Hướng dẫn ngắn bằng tiếng Việt: [kết nối SSH/MCP và quy trình người dùng/agent](../docs/lumi-tester-mcp-quickstart.vi.md).

## Runtime Strategy

The server resolves the `lumi-tester` executable in this order:

1. `LUMI_TESTER_BIN=/absolute/path/to/lumi-tester`
2. Bundled binary in `binaries/<platform>-<arch>/lumi-tester`
3. Repo-local development checkout at `lumi-tester/Cargo.toml` via `cargo run --`
4. `lumi-tester` from `PATH`

For normal users, install the CLI first:

```bash
curl -fsSL https://raw.githubusercontent.com/Nghi-NV/nl-tester/main/lumi-tester/scripts/install.sh | bash
```

Windows:

```powershell
iwr https://raw.githubusercontent.com/Nghi-NV/nl-tester/main/lumi-tester/scripts/install.ps1 -UseB | iex
```

## Bundling Binary Into The MCP Package

Build or download the native `lumi-tester` binary, then stage it:

```bash
npm run stage-binary -- /path/to/lumi-tester
npm pack
```

This copies the binary into:

```text
binaries/<platform>-<arch>/lumi-tester
```

The package can then run on another machine with the same OS/CPU without a
separate `lumi-tester` install.

## Tools

Start authoring with `get_authoring_guide`:

```json
{"topic":"overview"}
```

Topics are `overview`, `testcase`, `flow`, `commands`, and `examples`. They explain
MCP tools versus YAML commands, `data/components/runs`, reusable child inputs and
outputs, supported client tools, and a complete local three-file example. The
tool is read-only and works without a CLI, device or repo checkout. The AI host
creates files; this MCP tool does not generate or save YAML. Call `schema` for
the connected runtime's inventory, then validate/list before requested execution.

The canonical guide is
`lumi-tester/ai/codex-skill/lumi-tester-agent/references/authoring-guide.md`.
After editing it, run `python lumi-tester/scripts/sync-authoring-guide.py` from
the repo root; `--check` and the AI reference check detect stale packaged copies.
The npm package ships `resources/authoring-guide.md`, so installed MCP servers
do not depend on source-tree documentation paths.

Component testcase tools accept an optional `run` name and `data` JSON/CSV path.
`validate_yaml`/`list_tests` inspect every run when no name is supplied.
`run_test` selects the only run automatically, or requires `run` for a file with
multiple choices. Component runs use UI settings from child flows, always write
`run.json`, and do not apply legacy platform/report/snapshot defaults. Dataset
reports live in `record-N/`; their root `run.json` summarizes all records.

For the optional CLI-backed MCP integration test, set `LUMI_TESTER_TEST_BIN` to
the built CLI's absolute path before running `node --test`.

- `get_authoring_guide`
- `validate_yaml`
- `list_tests`
- `doctor`
- `schema`
- `run_test`
- `run_command`
- `read_report`
- `read_events`
- `read_artifact`
- `inspector_get`
- `suggest_selectors`

Agent workflow (use UI-specific steps only when the selected flows contain UI operations):

1. Read `get_authoring_guide` and `schema` before authoring. For UI execution,
   run `doctor` for the target UI platform. Supported doctor platforms are `android`,
   `android_auto`, `ios`, `web`, `macos`, `windows`, and `all`.
2. For a one-off action (a tap, a screenshot, a pinch/zoom check, poking at a
   screen to see what's there) use `run_command` directly - it runs one or more
   commands against a real device/app session with no YAML file involved.
   Reach for a YAML file + `run_test` only once the flow is worth keeping as a
   named, repeatable test case.
3. Run `validate_yaml` and stop on invalid YAML.
4. Run `list_tests` before using a command index.
5. Use `schema` when command/header shape is unclear.
6. Use `run_test` when execution is requested. Canonical UI flows enable
   report, snapshot, and `events.jsonl` by default; canonical protocol flows omit snapshots.
   Component testcases always emit `run.json`, use child flow targets, and enable
   events by default without adding global UI/report/snapshot options.
7. On failure, read `run.json` with `read_report`, then inspect `events.jsonl`
   with `read_events`.
8. Use `read_artifact` for failure XML/log text. Use `suggest_selectors` for
   Android UIAutomator XML selector candidates before falling back to points.

`run_command` supports `android`, `ios`, `macos`, and `windows` (not `web` or
`android_auto` - the underlying `lumi-tester shell` path doesn't cover those;
use `run_test` for them instead). All commands passed in one `run_command` call
share a single device session/connection, not one per command.

`run_test` supports `android`, `android_auto`, `ios`, `web`, `macos`, `windows`,
and `protocol`. Protocol-only tests need no phone or UI doctor.
Native desktop tests must run on the local desktop host being automated; macOS needs
Accessibility/Screen Recording permissions and Windows needs an interactive
desktop session.
