"""Argument-routing regressions for the distributable, dependency-free AI helper."""
import importlib.util
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HELPER = ROOT / "lumi-tester/ai/codex-skill/lumi-tester-agent/scripts/lumi_agent.py"
spec = importlib.util.spec_from_file_location("lumi_agent", HELPER)
helper = importlib.util.module_from_spec(spec)
spec.loader.exec_module(helper)


class HelperTests(unittest.TestCase):
    def test_named_run_has_events_but_no_global_ui_flags(self):
        args = helper.parse_agent_run(["case.yaml", "--run", "full", "--data", "rows.json"])
        self.assertEqual(args[:1], ["case.yaml"])
        self.assertIn("--run", args)
        self.assertIn("full", args)
        self.assertIn("--events-jsonl", args)
        self.assertIn("rows.json", args)
        for unsupported in ["--platform", "--report", "--snapshot"]:
            self.assertNotIn(unsupported, args)

    def test_protocol_run_has_no_snapshot(self):
        args = helper.parse_agent_run(["flow.yaml", "--platform", "protocol"])
        self.assertIn("--report", args)
        self.assertNotIn("--snapshot", args)

    def test_inspection_forwards_run_and_data(self):
        args = helper.parse_agent_path_json(["case.yaml", "--run", "hc", "--data", "rows.json"], "validate")
        self.assertEqual(args, ["case.yaml", "--json", "--run", "hc", "--data", "rows.json"])

    def test_check_testcase_preflights_selected_run_and_records_without_doctor(self):
        calls = []
        original = helper.run_lumi
        helper.run_lumi = lambda command, args: calls.append((command, args)) or 0
        try:
            self.assertEqual(helper.run_agent_check(["case.yaml", "--run-name", "hc", "--data", "rows.json", "--execute"]), 0)
        finally:
            helper.run_lumi = original
        self.assertEqual([name for name, _ in calls], ["validate", "list", "run"])
        for name, args in calls:
            self.assertIn("hc", args)
            self.assertIn("rows.json", args)
            self.assertNotIn("--snapshot", args)

    def test_protocol_check_does_not_call_device_doctor(self):
        calls = []
        original = helper.run_lumi
        helper.run_lumi = lambda command, args: calls.append((command, args)) or 0
        try:
            self.assertEqual(helper.run_agent_check(["flow.yaml", "--platform", "protocol", "--run"]), 0)
        finally:
            helper.run_lumi = original
        self.assertEqual([name for name, _ in calls], ["validate", "list", "run"])

    def test_existing_ui_debug_flags_remain(self):
        args = helper.parse_agent_run(["flow.yaml", "--platform", "android", "--command-index", "2"], require_command_index=True)
        for flag in ["--platform", "--report", "--snapshot", "--command-index"]:
            self.assertIn(flag, args)


if __name__ == "__main__":
    unittest.main()
