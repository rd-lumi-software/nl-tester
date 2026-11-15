# Lumi Tester Agent Guide

This repository contains Lumi Tester, a Rust CLI and desktop studio for Android,
iOS, Android Auto, and Web automation using YAML flows.

## Engineering Discipline

Adapted from the four principles in the
[Karpathy-inspired CLAUDE.md](https://github.com/multica-ai/andrej-karpathy-skills/blob/main/CLAUDE.md):

1. **Think before coding.** Read the applicable contract, plan, and existing diff.
   State material assumptions. If an ambiguity changes scope or behavior, ask a
   focused question instead of silently choosing an interpretation.
2. **Keep it simple.** Implement the smallest change that meets the current
   acceptance criteria. Avoid speculative features, unused abstractions, and
   configuration that the task does not require.
3. **Edit surgically.** Every changed line should serve the requested task.
   Preserve existing work and style; avoid unrelated refactors, formatting, or
   comment edits. Clean up only unused code introduced by your own changes.
4. **Work toward verified goals.** For plan-driven work, map each change to a
   checklist item and its verification. Finish and verify the current step before
   advancing. Report separately what has code, builds, passes tests, and meets
   the full acceptance gate; never mark a gate complete without fresh evidence.

## Agent Workflow

Use this loop when creating or debugging tests:

1. Author YAML using the canonical `header --- commands` format.
2. Validate without launching a device:
   ```bash
   cd lumi-tester
   cargo run -- validate path/to/test.yaml --json
   ```
3. Inspect runnable command indexes:
   ```bash
   cd lumi-tester
   cargo run -- list path/to/test.yaml --json
   ```
4. Run the full flow when validation passes:
   ```bash
   cd lumi-tester
   cargo run -- run path/to/test.yaml --platform android --report --snapshot --output ./output
   ```
5. Rerun one failing command while debugging:
   ```bash
   cd lumi-tester
   cargo run -- run path/to/test.yaml --platform android --command-index 3 --report --snapshot --output ./output
   ```
6. For runtime debugging, request structured events and read the manifest:
   ```bash
   cd lumi-tester
   cargo run -- run path/to/test.yaml --platform android --report --snapshot --events-jsonl --output ./output
   ```
   Read `output/events.jsonl`, `output/run.json`, and `output/test-results.json`.

## Environment Checks

Use `doctor --json` before runtime tests on a new machine:

```bash
cd lumi-tester
cargo run -- doctor --json
```

Use `--platform ios`, `--platform web`, or `--platform all` when needed.

Use `schema --json` to retrieve the bundled YAML schema:

```bash
cd lumi-tester
cargo run -- schema --json
```

## Canonical YAML

Prefer this format:

```yaml
platform: android
appId: com.example.app
tags:
  - smoke
defaultTimeout: 10000
---
- launchApp
- tap:
    id: "login_button"
- inputText: "test@example.com"
- see:
    text: "Welcome"
```

Avoid list-only YAML for new tests. Avoid top-level `steps:` unless integrating
with a system that requires it.

## Selector Priority

Prioritize user-facing, multi-language resilient selectors:

1. **`regex` / Shorthand (Recommended for most cases)**: Highly recommended for general UI, multi-language (e.g. `tap: "name|tên"`, `see: "Accept|Đồng ý"`), and dynamic text (`tap: "^Submit.*$"`).
2. **`id`**: Use when a stable, explicit resource ID / test ID actually exists in the hierarchy.
3. **`text` (`exact: true`)**: Single-locale stable text labels.
4. **Platform fields (`desc`, `accessibilityId`, `contentDesc`, `placeholder`)**: Use when specifically exposed by the platform/framework (Android, iOS, Web, Desktop).
5. **`role` / `type`** with `index`: Component structure fallback.
6. **`ocr`**: When native hierarchy cannot expose the text.
7. **`point`**: Last resort (percentages e.g. `"50%,80%"`).

### Regex Selector Shorthand

Lumi Tester automatically detects regex strings containing `|`, `.*`, `.+`, `[`, `(`, `^`, or `$`. You can write regex selectors directly in compact shorthand:

```yaml
- tap: "name|tên"
- see: "Accept|Đồng ý"
- waitUntilVisible: "^Order #\\d+$"
# Or structured format:
- tap:
    regex: "(Login|Đăng nhập)"
```

### Sub-Element Positioning (`align` / `offset`)

For composite items (e.g. `Switch` toggles, list rows with icons/buttons on edges), use `align` or `offset` with semantic selectors instead of raw screen coordinates:

```yaml
# Tap right side of switch row (where the toggle toggle is)
- tap:
    type: "Switch"
    index: 1
    align: right # Presets: left (10%), right (90%), top (10%), bottom (90%), center (50%)

# Custom percentage offset within element bounds:
- tap:
    id: "settings_row"
    offset: "85%,50%"
```

### Relative Positioning (`below`, `above`, `rightOf`, `leftOf`)

Target unlabeled or anonymous elements (e.g. Sliders, Icons, Input fields) by their relationship to nearby stable labels/anchors:

```yaml
# Tap/interact with Slider or View below the "30%" label:
- tap:
    type: "View"
    below: "30%"
    offset: "50%,50%"

# When multiple elements match in that direction, index > 0 is required:
- tap:
    type: "View"
    index: 1
    below: "Brightness"
```

### Continuous Drag & Slider Control (`drag`)

Use `drag` for sliders, seekbars, progress controls, canvas interactions, or reordering elements. Supported across **Android**, **iOS**, **Web**, **macOS**, and **Windows**:

```yaml
# Drag slider thumb from 0% (start) to 80% position:
- drag:
    from:
      type: "View"
      below: "Brightness"
      offset: "0%,50%"
    to:
      type: "View"
      below: "Brightness"
      offset: "80%,50%"
    duration: 500 # ms
```

### Index Rule
- Omit `index` when `index == 0` (or element is unique) to keep YAML clean.
- Always include explicit `index: N` when `index > 0` (when multiple matching elements exist).

For text entry, tap/focus the field first, then use `inputText`.

```yaml
- tap:
    id: "email"
- inputText: "user@example.com"
```

### Flat Control Flow & Data-Driven Execution

Keep flows flat, readable, and resilient by avoiding deeply nested conditional wrappers:

1. **Inline `when:` Modifier**: Attach `when:` directly to any action to dismiss dialogs or handle environment conditions:
```yaml
- tap: "Accept Cookies"
  when: { visible: "Accept Cookies" }

- tap: "Debug Mode"
  when: "${ENV} == 'staging'"
```

2. **Declarative Loops (`forEach:`)**:
```yaml
- forEach:
    item: user
    in:
      - { email: "u1@test.com", pass: "123" }
      - { email: "u2@test.com", pass: "456" }
    commands:
      - tap: "Email"
      - inputText: "${user.email}"
      - tap: "Password"
      - inputText: "${user.pass}"
      - tap: "Login"
```

3. **Pattern Branching (`match:`)**:
```yaml
- match: "${ROLE}"
  cases:
    admin:
      - tap: "Admin Panel"
    viewer:
      - see: "Overview"
  default:
    - see: "Unauthorized"
```

4. **Data-Driven Runs (`--data <file.csv|json>`)**:
Run single-record test flows across entire datasets from the CLI:
```bash
cd lumi-tester
cargo run -- run path/to/login.yaml --data users.csv --platform android --report
```

## Debugging Rules

- Always run `validate --json` before running device tests.
- Use `list --json` to discover `--command-index`; do not count indexes by hand.
- Treat unknown commands and unknown parse errors as authoring bugs, not runtime bugs.
- On runtime failure, inspect `output/test-results.json`, screenshots, UI XML, and logs.
- `output/run.json` is always written after executor finalization, even when full reports are disabled.
- `output/events.jsonl` is written when `--events-jsonl` is passed.
- Prefer minimal selector patches, then rerun the failing command index.

## Pre-Commit & Release Verification Gates

Before committing changes, pushing tags, or opening PRs, always execute the automated pre-commit verification pipeline:

```bash
./scripts/pre-commit-check.sh
```

This verification gate guarantees:
1. **Shell syntax (`bash -n`)**: Validates all scripts in `lumi-tester/scripts/` and root `install.sh`.
2. **AI references & schema sync**: Ensures `commands.csv`, `selectors.csv`, and `lumi-test.schema.json` match all parser commands/aliases.
3. **Package manager manifests**: Verifies Homebrew / Scoop / Chocolatey manifest generators.
4. **MCP unit tests**: Runs `npm test` across `lumi-tester-mcp`.
5. **VS Code extension tests**: Runs `npm test` across `lumi-tester-vscode`.
6. **Rust core tests**: Runs `cargo test --manifest-path lumi-tester/Cargo.toml`.
