#!/usr/bin/env python3
"""Small helper for running Lumi Tester agent commands from any workspace."""

from __future__ import annotations

import argparse
import json
import shlex
import shutil
import subprocess
import sys
from pathlib import Path


LUMI_COMMANDS = [
    "ai",
    "camera",
    "devices",
    "doctor",
    "docs",
    "extension",
    "inspect",
    "jig",
    "list",
    "record",
    "report",
    "requirements-coverage",
    "run",
    "schema",
    "shell",
    "suggest-selectors",
    "system",
    "update",
    "validate",
    "version",
    "which",
]

AGENT_COMMANDS = [
    "agent-check",
    "agent-debug",
    "agent-doctor",
    "agent-list",
    "agent-run",
    "agent-schema",
    "agent-validate",
]

PLATFORMS = ["android", "android_auto", "ios", "web", "macos", "windows", "protocol"]


def find_repo_root(start: Path) -> Path | None:
    current = start.resolve()
    for candidate in [current, *current.parents]:
        if (candidate / "lumi-tester" / "Cargo.toml").exists():
            return candidate
    return None


def build_command(command: str, extra: list[str]) -> tuple[list[str], Path | None]:
    repo = find_repo_root(Path.cwd())
    if repo is not None:
        manifest = repo / "lumi-tester" / "Cargo.toml"
        return [
            "cargo",
            "run",
            "--manifest-path",
            str(manifest),
            "--",
            command,
            *extra,
        ], None

    binary = shutil.which("lumi-tester")
    if binary:
        return [binary, command, *extra], None

    raise SystemExit(
        "Could not find repo-local lumi-tester/Cargo.toml or installed lumi-tester binary"
    )


def run_lumi(command: str, extra: list[str]) -> int:
    invocation, cwd = build_command(command, extra)
    proc = subprocess.run(invocation, cwd=cwd, text=True, capture_output=True)

    if proc.stdout:
        print(proc.stdout, end="")
    if proc.stderr:
        print(proc.stderr, end="", file=sys.stderr)

    if command in {"devices", "doctor", "list", "schema", "validate"} and proc.stdout.strip():
        try:
            json.loads(proc.stdout)
        except json.JSONDecodeError:
            pass

    return proc.returncode


def parse_passthrough(argv: list[str]) -> tuple[str, list[str]]:
    parser = argparse.ArgumentParser(description="Run Lumi Tester commands for agents")
    parser.add_argument(
        "command",
        choices=[*LUMI_COMMANDS, *AGENT_COMMANDS],
        help="Lumi Tester command to run",
    )
    parser.add_argument("extra", nargs=argparse.REMAINDER)
    parsed = parser.parse_args(argv)
    return parsed.command, parsed.extra


def parse_agent_run(argv: list[str], *, require_command_index: bool = False) -> list[str]:
    parser = argparse.ArgumentParser(
        description="Run a Lumi test with debug-friendly artifacts enabled"
    )
    parser.add_argument("path", help="YAML file or test directory")
    parser.add_argument("--platform", choices=PLATFORMS)
    parser.add_argument("--run", dest="run_name", help="Named component testcase run")
    parser.add_argument("--device", help="Android serial, iOS UDID, or browser/device target")
    parser.add_argument("--output", default="./output/lumi-agent")
    parser.add_argument("--command-index", type=int, required=require_command_index)
    parsed, unknown = parser.parse_known_args(argv)
    if parsed.run_name is not None:
        if parsed.platform or parsed.device or parsed.command_index is not None:
            parser.error("testcase runs declare UI targets in child flows and do not support --command-index")
        extra = [parsed.path, "--run", parsed.run_name]
    else:
        if not parsed.platform:
            parser.error("supply --platform for a canonical flow or --run NAME for a testcase")
        extra = [parsed.path, "--platform", parsed.platform, "--report"]
        if parsed.platform != "protocol":
            extra.append("--snapshot")
    extra.extend(["--events-jsonl", "--output", parsed.output])
    if parsed.device:
        extra.extend(["--device", parsed.device])
    if parsed.command_index is not None:
        extra.extend(["--command-index", str(parsed.command_index)])
    extra.extend(unknown)
    return extra


def parse_agent_path_json(argv: list[str], command: str) -> list[str]:
    parser = argparse.ArgumentParser(description=f"Run Lumi {command} with JSON output")
    parser.add_argument("path", help="YAML file or test directory")
    parser.add_argument("--run", dest="run_name")
    parser.add_argument("--data")
    parsed = parser.parse_args(argv)
    extra = [parsed.path, "--json"]
    if parsed.run_name is not None:
        extra.extend(["--run", parsed.run_name])
    if parsed.data:
        extra.extend(["--data", parsed.data])
    return extra


def parse_agent_doctor(argv: list[str]) -> list[str]:
    parser = argparse.ArgumentParser(description="Run Lumi doctor with JSON output")
    parser.add_argument("--platform", required=True, choices=[p for p in PLATFORMS if p != "protocol"])
    parsed = parser.parse_args(argv)
    return ["--platform", parsed.platform, "--json"]


def parse_agent_check(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run Lumi authoring gates and optional runtime execution"
    )
    parser.add_argument("path", help="YAML file or test directory")
    parser.add_argument("--platform", choices=PLATFORMS)
    parser.add_argument("--device", help="Android serial, iOS UDID, or browser/device target")
    parser.add_argument("--run-name", help="Select a component testcase run")
    parser.add_argument("--data", help="CSV/JSON data records")
    parser.add_argument("--output", default="./output/lumi-agent")
    parser.add_argument(
        "--summary-json",
        help="Write a compact JSON summary for AI final-answer evidence",
    )
    parser.add_argument(
        "--run",
        "--execute",
        action="store_true",
        help="Run the test after validate/list and doctor pass",
    )
    parsed, unknown = parser.parse_known_args(argv)
    parsed.extra = unknown
    parsed.command_line = shlex.join(["agent-check", *argv])
    if parsed.run_name is not None and (parsed.platform or parsed.device):
        parser.error("testcase targets must be declared in child flows, not global --platform/--device")
    if parsed.run and not (parsed.platform or parsed.run_name is not None):
        parser.error("--execute/--run requires --platform or --run-name")
    return parsed


def write_agent_check_summary(
    parsed: argparse.Namespace,
    steps: list[dict[str, object]],
    status: str,
    runtime_status: str,
    exit_code: int,
) -> None:
    if not parsed.summary_json:
        return
    summary_path = Path(parsed.summary_json)
    summary_path.parent.mkdir(parents=True, exist_ok=True)
    summary = {
        "status": status,
        "exitCode": exit_code,
        "path": parsed.path,
        "platform": parsed.platform,
        "device": parsed.device,
        "runRequested": parsed.run,
        "runName": parsed.run_name,
        "data": parsed.data,
        "runtimeStatus": runtime_status,
        "output": parsed.output if parsed.run else None,
        "commandLine": parsed.command_line,
        "steps": steps,
    }
    summary_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")


def lumi_command_string(command: str, extra: list[str]) -> str:
    return shlex.join(["lumi-tester", command, *extra])


def run_agent_check(argv: list[str]) -> int:
    parsed = parse_agent_check(argv)
    steps: list[dict[str, object]] = []

    print("== lumi agent-check: validate --json ==", file=sys.stderr)
    inspect_options = []
    if parsed.run_name is not None:
        inspect_options.extend(["--run", parsed.run_name])
        if parsed.data:
            inspect_options.extend(["--data", parsed.data])
    validate_extra = [parsed.path, "--json", *inspect_options]
    code = run_lumi("validate", validate_extra)
    steps.append(
        {
            "name": "validate",
            "command": lumi_command_string("validate", validate_extra),
            "passed": code == 0,
            "exitCode": code,
        }
    )
    if code != 0:
        print("== lumi agent-check: validate FAILED ==", file=sys.stderr)
        write_agent_check_summary(parsed, steps, "failed", "not_checked", code)
        return code
    print("== lumi agent-check: validate PASSED ==", file=sys.stderr)

    print("== lumi agent-check: list --json ==", file=sys.stderr)
    list_extra = [parsed.path, "--json", *inspect_options]
    code = run_lumi("list", list_extra)
    steps.append(
        {
            "name": "list",
            "command": lumi_command_string("list", list_extra),
            "passed": code == 0,
            "exitCode": code,
        }
    )
    if code != 0:
        print("== lumi agent-check: list FAILED ==", file=sys.stderr)
        write_agent_check_summary(parsed, steps, "failed", "not_checked", code)
        return code
    print("== lumi agent-check: list PASSED ==", file=sys.stderr)

    if parsed.platform and parsed.platform != "protocol":
        print("== lumi agent-check: doctor --json ==", file=sys.stderr)
        doctor_extra = ["--platform", parsed.platform, "--json"]
        code = run_lumi("doctor", doctor_extra)
        steps.append(
            {
                "name": "doctor",
                "command": lumi_command_string("doctor", doctor_extra),
                "passed": code == 0,
                "exitCode": code,
            }
        )
        if code != 0:
            print("== lumi agent-check: doctor BLOCKED ==", file=sys.stderr)
            write_agent_check_summary(parsed, steps, "blocked", "blocked", code)
            return code
        print("== lumi agent-check: doctor PASSED ==", file=sys.stderr)

    if parsed.run:
        print("== lumi agent-check: run with artifacts ==", file=sys.stderr)
        run_extra = parse_agent_run(
            [
                parsed.path,
                *(["--run", parsed.run_name] if parsed.run_name is not None else ["--platform", parsed.platform]),
                "--output",
                parsed.output,
                *(["--device", parsed.device] if parsed.device else []),
                *(["--data", parsed.data] if parsed.data else []),
                *parsed.extra,
            ]
        )
        code = run_lumi(
            "run",
            run_extra,
        )
        steps.append(
            {
                "name": "run",
                "command": lumi_command_string("run", run_extra),
                "passed": code == 0,
                "exitCode": code,
            }
        )
        if code != 0:
            print("== lumi agent-check: run FAILED ==", file=sys.stderr)
            write_agent_check_summary(parsed, steps, "failed", "failed", code)
            return code
        print("== lumi agent-check: run PASSED ==", file=sys.stderr)

    print("== lumi agent-check: PASS ==", file=sys.stderr)
    runtime_status = "passed" if parsed.run else ("not_run" if parsed.platform else "not_checked")
    write_agent_check_summary(parsed, steps, "passed", runtime_status, 0)
    return 0


def main(argv: list[str] | None = None) -> int:
    command, extra = parse_passthrough(sys.argv[1:] if argv is None else argv)

    if command == "agent-check":
        return run_agent_check(extra)
    if command == "agent-run":
        return run_lumi("run", parse_agent_run(extra))
    if command == "agent-debug":
        return run_lumi("run", parse_agent_run(extra, require_command_index=True))
    if command == "agent-validate":
        return run_lumi("validate", parse_agent_path_json(extra, "validate"))
    if command == "agent-list":
        return run_lumi("list", parse_agent_path_json(extra, "list"))
    if command == "agent-doctor":
        return run_lumi("doctor", parse_agent_doctor(extra))
    if command == "agent-schema":
        return run_lumi("schema", ["--json", *extra])

    return run_lumi(command, extra)


if __name__ == "__main__":
    raise SystemExit(main())
