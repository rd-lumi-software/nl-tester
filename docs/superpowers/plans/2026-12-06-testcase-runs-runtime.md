# Testcase runs runtime implementation plan

**Goal:** Execute the agreed `data/components/flow+with/runs` testcase contract through the existing general-purpose runner, without application-specific Rust logic.

**Architecture:** Normalize one selected run into the existing execution plan. Preserve prototype and canonical entry points. Keep sessions, outputs, drivers and cleanup local to each execution; pass only explicit `with` values into child flow inputs. Real/fake binding selection is deferred by the user.

**Tech stack:** Rust, serde_yaml/serde_json, Tokio, Clap; existing protocol tools and UI bridge.

Work in the current feature branch because the implementation depends on uncommitted prototype code. Do not discard, stash or commit existing work. Execute inline with test-first changes and review after each task.

## 1. Parse and normalize the new contract

Files: `lumi-tester/src/components/model.rs`, `lumi-tester/tests/testcase_runs.rs`.

- [x] Add failing integration tests using a real temporary testcase: typed `with`, output references, numeric step gaps, independent run selection, invalid names/refs/data, and legacy compatibility.
- [x] Run `cargo test --manifest-path lumi-tester/Cargo.toml --test testcase_runs` and confirm the missing-schema failure.
- [x] Add `load_selected(path, run, data)` and run enumeration; normalize `runs.<name>.steps/cleanup` into the existing plan, keeping numeric sort and allowing gaps only for the new schema. Reject mixing old and new fields. Require explicit selection when execution has multiple runs.
- [x] Validate output producers separately per run; resolve `data` only at binding boundaries. Keep child flow input/local scopes independent.

## 2. Execute selected runs and preserve lifecycle

Files: `lumi-tester/src/components/mod.rs`, `lumi-tester/tests/testcase_runs.rs`.

- [x] Add failing tests for cleanup after failures, continued cleanup after a cleanup failure, scoped child inputs, typed nested outputs, and unselected components not initializing UI/network.
- [x] Implement selected-run APIs and share the existing execution body. Add selected run to reports/events, retain original errors, and preserve existing teardown/session finalization.
- [x] Keep existing prototype APIs working; run both testcase and prototype suites.

## 3. CLI, data records and MCP

Files: `lumi-tester/src/main.rs`, `lumi-tester/src/components/data.rs`, `lumi-tester-mcp/src/server.js`, CLI integration tests.

- [x] Add CLI tests calling validate/list/run with `--run`, unknown run and `--data` records; verify report identity and no execution on preflight errors.
- [x] Add `--run` to run/validate/list. Offline operations without selection inspect all runs; execution requires selection if multiple exist. Reject `--run` for canonical flows.
- [x] Read JSON objects/arrays preserving types; CSV fields remain strings. Recursively overlay each record on testcase data. Validate every record before any execution, then execute each record independently into numbered output folders.
- [x] Expose the same run selection and data file options through MCP without changing existing defaults.

## 4. Schema, examples and verification

Files: `lumi-tester/schema/lumi-test.schema.json`, `docs/examples/testcase-runs/`, `docs/superpowers/specs/2026-12-06-testcase-organization-options.md`.

- [x] Publish a schema branch for the new testcase alongside canonical flows and retain prototype compatibility.
- [x] Add runnable examples with local assertions/nested child flows, multiple run choices, cleanup, and typed JSON records. Update the design document to `runs`, explain numeric gaps and actual supported capabilities.
- [x] Validate/list/run the examples without a device; inspect run.json and events.jsonl.
- [x] Run focused integration tests, Rust library/binary tests, schema/reference checks and available connector tests. Report any pre-existing Windows failures and missing Node/npm rather than claiming full pipeline success.

## Deferred

Automatic binding substitution, server/responder tools, complete App/Cloud/Device simulators, new protocols, and feature-specific flow libraries require separate work. This change does not claim that the illustrative HC flows in the design document already exist or that actual HC integration has been tested.

## Verification record (2026-12-06)

- Full Rust invocation without exclusions reproduced the two known Windows failures: `camera::launcher::tests::discovers_env_profile_and_camera_yaml_from_workspace` and `tests::collect_test_files_includes_nested_subflows`. No unrelated fixes were made.
- `CARGO_INCREMENTAL=0 cargo test --manifest-path lumi-tester/Cargo.toml --no-fail-fast -- --skip camera::launcher::tests::discovers_env_profile_and_camera_yaml_from_workspace --skip tests::collect_test_files_includes_nested_subflows`: **235 passed, 2 filtered out**. Includes 9 new testcase runtime tests and the existing protocol/prototype/TLS suites.
- Portable Node v22.14.0 in the OS temporary directory: MCP `node --test` with `LUMI_TESTER_TEST_BIN` pointing at the built CLI: **7 passed**, including actual MCP client/server and testcase/dataset execution.
- `python lumi-tester/scripts/check-ai-reference.py`: passed. JSON Schema validated with jsonschema; all 15 illustrative testcase blocks use the new schema. All 20 YAML/JSON blocks parse.
- Real CLI smoke of `docs/examples/testcase-runs/case.yaml`: validate all runs, list one run, execute single run and two typed records, inspect cleanup/run identity/distinct run IDs/events/bundled schema: passed.
- Red cases observed before fixes: new schema rejected; missing caller scope accepted; invalid second record detected after first execution; deferred nested output rejected; auto-selected dataset run identity omitted.
- Reviewer findings about MCP automatic selection and resolved-record preflight were fixed and covered by tests. No server/responder or binding override machinery was added.
- The release/pre-commit pipeline was not claimed as passing. VS Code extension compile/tests were not run; no extension code changed. No commit, push, PR, or real HC execution was performed.
- D: initially had approximately 180 MB free, causing linker PDB failure. Generated incremental build cache was moved to the OS temporary directory on C:, freeing over 13 GB; source changes were preserved. Verification used incremental compilation disabled for the process only.
