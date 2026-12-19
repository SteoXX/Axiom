"""Offline harness. All launches terminate in a disposable recording executable."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from uuid import uuid4

GATE = Path(__file__).with_name("qualify_t3.py").resolve()
POLICY = "The running server (pid 123, started today) runs without a policy, as installed."
PROJECT = str(uuid4())
THREAD = "mcp:" + str(uuid4())


def start(role="plan", effort="medium", model="gpt-6.2-sol", provider="codex"):
    title = f"Axiom {role} {uuid4()}" + (" v1" if role == "plan" else "")
    return ["thread", "start", PROJECT, "-", "--provider", provider, "--model", model,
            "--option", f"reasoningEffort={effort}", "--title", title, "--json"]


class Gate(unittest.TestCase):
    gate = GATE
    milestone = "M8"
    limit = 5
    def setUp(self):
        dir_ = tempfile.TemporaryDirectory()
        self.addCleanup(dir_.cleanup)
        self.root = Path(dir_.name)
        self.ledger = self.root / "turns"
        t3 = self.root / "fake t3"
        self.env = dict(os.environ, T3CODE_HOME=str(self.root), CODEX_HOME=str(self.root))
        self.env.pop("OPENAI_BASE_URL", None)
        self.env[f"AXIOM_{self.milestone}_T3"] = str(t3)
        self.env[f"AXIOM_{self.milestone}_LEDGER"] = str(self.ledger)
        self.catalog = self.root / "models_cache.json"
        self.catalog.write_text(json.dumps({"models": [
            {"slug": model, "visibility": "list", "supported_reasoning_levels": [{"effort": effort}]}
            for model, effort in [("gpt-6.2-sol", "medium"), ("gpt-6.1-terra", "high")]
        ]}))
        t3.write_text("""#!/bin/sh
set -eu
case "$1" in
    --version) echo 't3 v0.1.16' ;;
    policy) cat policy ;;
    thread)
        if [ "$3" = --help ]; then
            [ "$2" != "${MISSING:-none}" ] || exit 1
            echo "  t3 thread $2 [flags]"
            echo FLAGS
            printf '  %s\\n' --provider --model --option --title --messages --project
            if [ "$2" = "${WRAPPED:-none}" ]; then
                echo '             --json is unavailable for configure'
                echo 'GLOBAL FLAGS'
            fi
            echo '  --json  Print JSON'
            exit 0
        fi
        case "$2" in
        start) cat >/dev/null; echo start >> launches; exit "${FAIL:-0}" ;;
        show) cat show ;;
        configure) [ "$#" = 4 ] && [ "$4" = --json ] && cat selection ;;
        *) exit 5 ;;
    esac ;;
    *) exit 5 ;;
esac
""")
        t3.chmod(0o700)
        (self.root / "policy").write_text(POLICY)
        (self.root / "axiom-worker-policy").write_text("axiom-single-worker-v2\n2\n" + POLICY + "\n")
        (self.root / "launches").touch()
        self.assertEqual(self.invoke(["init"]).returncode, 0)

    def invoke(self, args):
        return subprocess.run([self.gate, *args], env=self.env, cwd=self.root, capture_output=True,
                              input="private-marker", text=True, timeout=10)

    def test_only_exact_test_routes_reach_the_provider(self):
        valid = start()
        for args in [start(model="gpt-6.3-astra"), start(effort="high"), start("feature"),
                     start("review"), start("unknown"), start(provider="api"),
                     valid + ["--option", "reasoningEffort=low"], ["thread", "send", THREAD, "-", "--json"],
                     ["thread", "configure", THREAD, "--provider", "codex", "--model", "other"]]:
            self.assertNotEqual(self.invoke(args).returncode, 0)
        self.assertFalse((self.root / "launches").read_text())
        self.assertEqual(self.invoke(valid).returncode, 0)
        self.assertEqual(self.invoke(start("review", "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.invoke(start("feature", "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.invoke(start("fix", "high", "gpt-6.1-terra")).returncode, 0)
        log = self.ledger.read_text()
        self.assertIn("4 fix gpt-6.1-terra high", log)
        self.assertIn("1 plan gpt-6.2-sol medium", log)
        self.assertIn("2 review gpt-6.1-terra high", log)
        self.assertIn("3 feature gpt-6.1-terra high", log)
        self.assertNotIn("private-marker", log)
        self.assertNotIn(PROJECT, log)

    def test_lost_receipt_and_parallel_starts_cannot_reset_or_exceed_the_cap(self):
        self.env["FAIL"] = "1"
        first = start()
        self.assertNotEqual(self.invoke(first).returncode, 0)
        self.env.pop("FAIL")
        self.assertNotEqual(self.invoke(first).returncode, 0)
        self.assertNotEqual(self.invoke(["init"]).returncode, 0)
        with ThreadPoolExecutor(8) as pool:
            outcomes = list(pool.map(self.invoke, [start("feature", "high", "gpt-6.1-terra") for _ in range(8)]))
        self.assertEqual(sum(r.returncode == 0 for r in outcomes), self.limit - 1)
        self.assertEqual((self.root / "launches").read_text().splitlines(), ["start"] * self.limit)

    def test_missing_or_damaged_ledger_and_replaced_worker_refuse_dispatch(self):
        policy = self.root / "policy"
        policy.write_text("changed")
        self.assertNotEqual(self.invoke(start()).returncode, 0)
        policy.write_text(POLICY)
        self.ledger.write_text(self.ledger.read_text() + "incomplete")
        self.assertNotEqual(self.invoke(start()).returncode, 0)
        self.ledger.unlink()
        self.assertNotEqual(self.invoke(start()).returncode, 0)
        self.assertFalse((self.root / "launches").read_text())

    def test_missing_model_or_wrong_effort_stops_only_affected_launch(self):
        models = json.loads(self.catalog.read_text())["models"]
        for disabled in [[], [dict(models[1], visibility="hide")],
                         [dict(models[1], supported_reasoning_levels=[{"effort": "low"}])]]:
            self.catalog.write_text(json.dumps({"models": models[:1] + disabled}))
            self.assertNotEqual(self.invoke(start("review", "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.ledger.read_text(), f"axiom-{self.milestone.lower()}-v1\n")
        self.assertEqual(self.invoke(start()).returncode, 0)
        self.assertEqual((self.root / "launches").read_text().splitlines(), ["start"])

    def test_all_required_controls_are_checked_before_each_role(self):
        for command in ["configure", "show", "list", "start"]:
            self.env["MISSING"] = command
            for role in ["plan", "feature", "review", "fix"]:
                self.assertNotEqual(self.invoke(start() if role == "plan" else start(role, "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.ledger.read_text(), f"axiom-{self.milestone.lower()}-v1\n")
        self.assertFalse((self.root / "launches").read_text())

    def test_description_and_global_flags_cannot_advertise_json(self):
        self.env["WRAPPED"] = "configure"
        for role in ["plan", "feature", "review", "fix"]:
            self.assertNotEqual(self.invoke(start() if role == "plan" else start(role, "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.ledger.read_text(), f"axiom-{self.milestone.lower()}-v1\n")
        self.assertFalse((self.root / "launches").read_text())

    def test_customized_profile_never_reserves_a_planning_turn(self):
        migration = (GATE.parents[2] /
                     "crates/providers/tests/fixtures/t3-worker-0.1.16.json").read_bytes()
        settings = self.root / "userdata/settings.json"
        settings.parent.mkdir()
        for contents in [b"{}", migration + b" ", b" " + migration[1:]]:
            settings.write_bytes(contents)
            self.assertNotEqual(self.invoke(start()).returncode, 0)
        settings.unlink()
        settings.symlink_to(self.root / "absent")
        self.assertNotEqual(self.invoke(start()).returncode, 0)
        self.assertEqual(self.ledger.read_text(), f"axiom-{self.milestone.lower()}-v1\n")
        self.assertFalse((self.root / "launches").read_text())
        settings.unlink()
        settings.write_bytes(migration)
        self.assertEqual(self.invoke(start()).returncode, 0)

    def test_show_requires_matching_model_and_one_configured_effort(self):
        args = ["thread", "show", THREAD, "--messages", "100", "--json"]
        report = {"thread": {"threadId": THREAD, "providerInstanceId": "codex",
                             "title": start("feature", "high", "gpt-6.1-terra")[-2], "model": "gpt-6.1-terra"}}
        (self.root / "show").write_text(json.dumps(report))
        selection = {"instanceId": "codex", "model": "gpt-6.1-terra",
                     "options": [{"id": "reasoningEffort", "value": "high"}]}
        path = self.root / "selection"
        path.write_text(json.dumps(selection))
        self.assertEqual(json.loads(self.invoke(args).stdout), report)
        path.write_text(json.dumps(selection).replace('"value":', '"value":"high","value":'))
        for command in [args, ["thread", "configure", THREAD, "--json"]]:
            result = self.invoke(command)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(result.stdout)
        for override in [{"instanceId": "other"}, {"model": "gpt-6.3-astra"}, {"options": []},
                         {"options": [{"id": "reasoningEffort", "value": "low"}]}]:
            path.write_text(json.dumps(selection | override))
            result = self.invoke(args)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(result.stdout)
        self.assertEqual(self.ledger.read_text(), f"axiom-{self.milestone.lower()}-v1\n")


if __name__ == "__main__":
    unittest.main()
