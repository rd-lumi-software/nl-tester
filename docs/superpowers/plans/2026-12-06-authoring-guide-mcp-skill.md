# MCP authoring guide and agent skill plan

**Goal:** Let an AI discover supported YAML operations and author connected testcase/child flows through MCP or the installed Lumi skill.

**Architecture:** One canonical `references/authoring-guide.md` contains five focused topics. Bundle identical copies in the alternate/workspace skill and MCP npm resources, with a deterministic sync/check script. Expose a read-only MCP tool; keep file creation with the host AI. Use `schema` for the connected runtime's actual command inventory. Update Python helper routing without changing the meaning of existing execution flags.

**Scope:** Authoring documentation, discovery, helper arguments and packaging; no new protocol, business-specific command, YAML generator service or automatic real/fake override.

## Tasks

- [x] RED: Add MCP tests for tool discovery, topic sections, package-only access and read-only operation without a CLI. Add helper tests for named testcase runs, dataset preflight flags, canonical protocol without snapshots/doctor and existing UI arguments. Run to observe the missing tool and argument behavior.
- [x] Implement `get_authoring_guide(topic)` using packaged Markdown, with overview default and explicit invalid-topic errors. Explain MCP tools versus YAML commands and runtime-dependent supported capabilities.
- [x] Write a complete runnable three-file example, passing data into child inputs and forwarding outputs; include cleanup/run selection/datasets and current limitations. Sync identical guide copies for Codex, Antigravity, workspace skill and MCP package.
- [x] Update SKILL.md routing, reference index/design guidance and helper. Keep `agent-check --run` execution boolean, add `--execute` alias and `--run-name` selection; `agent-run --run NAME` selects testcase mode. Preserve canonical UI invocation behavior and support protocol mode without UI artifacts.
- [x] Include the guide in Rust/shell/PowerShell skill installers and npm resources. Add sync/packaging checks so distributed installs cannot omit the guide.
- [x] GREEN: Run MCP, helper, schema/reference and installer syntax tests. Validate/list/execute guide examples with the existing CLI. Run a focused skill review for UI-only assumptions, invented endpoints and executable/proposed feature confusion. Keep all existing uncommitted work; do not commit/publish.

## Verification

- Observed RED before implementation: missing MCP tool/resource and unsupported helper flags.
- MCP: 9/9 tests passed with the built CLI, including a package-only authoring tool test without a runtime or source workspace.
- Helper: 6/6 argument-routing tests passed; named-run dataset preflight/execution also passed against the built CLI.
- Extracted the three documented YAML files unchanged: validate/list, full run, partial run, cleanup and two-record dataset execution passed.
- AI references, identical guide copies, installer manifests, Bash/PowerShell syntax and git diff whitespace checks passed.
- cargo check --bin lumi-tester passed, with existing warnings.
- Independent read-only code review found no blocking issues. Skill baseline/retest confirmed correct protocol/testcase routing and no invented integration or simulator assumptions.
- Canonical dataset checks validate/list structure; dataset values apply during execution. This difference from named testcase preflight is explicit in the guide.
- No commit, publish, installed release download or real HC execution was performed.
