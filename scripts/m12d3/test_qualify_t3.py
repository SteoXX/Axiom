"""Offline gate tests. No installed Codex, T3, service, network or credentials."""
import os
from pathlib import Path
import subprocess
import sys
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(SCRIPTS / "m8"), str(SCRIPTS)]
import test_qualify_t3 as historical
import serve_workers
from concurrent.futures import ThreadPoolExecutor
from test_qualify_t3 import PROJECT, THREAD, start


class Gate(historical.Gate):
    gate = Path(__file__).with_name("qualify_t3.py").resolve()
    milestone = "M12D3"
    limit = 4

    def invoke(self, args):
        if args == ["init"] and not (self.root / "codex").exists():
            for key in ("CODEX_API_KEY", "OPENAI_API_KEY", "ACCOUNT"):
                self.env.pop(key, None)
            codex = self.root / "codex"
            codex.write_text("""#!/bin/sh
case "$*" in
    --version) echo 'codex-cli 0.178.0' ;;
    'login status') echo "${ACCOUNT:-Logged in using ChatGPT}" ;;
    *) exit 10 ;;
esac
""")
            codex.chmod(0o700)
            host = self.root / "codex-code-mode-host"
            host.write_text("#!/bin/sh\nexit 99\n")
            host.chmod(0o700)
            self.env["SQLITE_TMPDIR"] = str(self.root)
            self.env.update(AXIOM_M12D3_HOME=str(self.root), AXIOM_M12D3_CODEX=str(codex),
                            AXIOM_CODEX_PATH=str(codex))
            (self.root / ".axiom-worker-home").write_bytes(serve_workers.MARKER)
        return super().invoke(args)

    def test_only_exact_test_routes_reach_the_provider(self):
        valid = start()
        for args in [start(model="gpt-6.3-astra"), start(effort="high"), start("feature"),
                     start("review"), start("unknown"), start(provider="api"),
                     valid + ["--option", "reasoningEffort=low"], ["thread", "send", THREAD, "-", "--json"],
                     ["thread", "configure", THREAD, "--provider", "codex", "--model", "other"]]:
            self.assertNotEqual(self.invoke(args).returncode, 0)
        self.assertFalse((self.root / "launches").read_text())
        self.assertEqual(self.invoke(valid).returncode, 0)
        self.assertEqual(self.invoke(start("fix", "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.invoke(start("feature", "high", "gpt-6.1-terra")).returncode, 0)
        self.assertEqual(self.invoke(start("review", "high", "gpt-6.1-terra")).returncode, 0)
        log = self.ledger.read_text()
        self.assertIn("4 review gpt-6.1-terra high", log)
        self.assertIn("1 plan gpt-6.2-sol medium", log)
        self.assertIn("2 fix gpt-6.1-terra high", log)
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
        self.assertEqual(sum(r.returncode == 0 for r in outcomes), self.limit - 2)
        for role in ("plan", "feature", "fix"):
            args = start() if role == "plan" else start(role, "high", "gpt-6.1-terra")
            self.assertNotEqual(self.invoke(args).returncode, 0)
        for code in (True, False):
            self.assertEqual(self.invoke(start("review", "high", "gpt-6.1-terra")).returncode == 0, code)
        self.assertEqual((self.root / "launches").read_text().splitlines(), ["start"] * self.limit)

    def test_missing_host_or_unusable_scratch_does_not_spend_a_turn(self):
        host = self.root / "codex-code-mode-host"
        for mode in (0o600, None, 0o700):
            if mode is None:
                host.unlink()
            else:
                host.touch()
                host.chmod(mode)
            if mode == 0o700:
                self.env["SQLITE_TMPDIR"] = str(self.root / "missing")
            self.assertNotEqual(self.invoke(historical.start()).returncode, 0)
            self.assertEqual(self.ledger.read_text(), "axiom-m12d3-v1\n")
            self.assertFalse((self.root / "launches").read_text())

    def test_unverified_catalog_cannot_advertise_or_reserve(self):
        def blocked():
            self.assertNotEqual(self.invoke(["catalog", "plan"]).returncode, 0)
            self.assertNotEqual(self.invoke(historical.start()).returncode, 0)
            self.assertEqual(self.ledger.read_text(), "axiom-m12d3-v1\n")
            self.assertFalse((self.root / "launches").read_text())

        os.utime(self.catalog, (0, 0))
        blocked()
        os.utime(self.catalog)
        other = self.catalog.rename(self.root / "redirect")
        self.catalog.symlink_to(other)
        blocked()

    def test_isolation_and_billing_before_spending(self):
        for key in ["OPENAI_API_KEY", "CODEX_API_KEY", "OPENAI_BASE_URL", "ACCOUNT", "AXIOM_M12D3_HOME"]:
            self.env[key] = "unexpected"
            self.assertNotEqual(self.invoke(historical.start()).returncode, 0)
            del self.env[key]
        self.env["AXIOM_M12D3_HOME"] = str(self.root)
        for args in [["serve"], ["serve", "--host", "0.0.0.0"],
                     ["serve", "--host", "127.0.0.1", "--lan"]]:
            self.assertNotEqual(self.invoke(args).returncode, 0)
        self.assertEqual(self.ledger.read_text(), "axiom-m12d3-v1\n")
        old = self.root / "old.turns"
        for name in ("m8", "m10", "m11", "m12b", "m12d", "m12d2"):
            before = f"axiom-{name}-v1\n"
            old.write_text(before)
            self.env["AXIOM_M12D3_LEDGER"] = str(old)
            self.assertNotEqual(self.invoke(historical.start()).returncode, 0)
            self.assertEqual(old.read_text(), before)
        self.assertFalse((self.root / "launches").read_text())

    def test_loopback_exec_preserves_supervisor_pid_and_reserves_nothing(self):
        # Exercise the actual launcher in a fresh interpreter, replace only
        # the policy file read. The unmodified path is also checked with bwrap locally.
        t3 = Path(self.env["AXIOM_M12D3_T3"])
        t3.write_text("""#!/bin/sh
case "$*" in
    --version) echo 't3 v0.1.16' ;;
    'serve --host 127.0.0.1') echo $$ ;;
    *) exit 1 ;;
esac
""")
        self.env["T3CODE_CODEX_LAUNCH_ARGS"] = serve_workers.ARGS
        code = """
import runpy, sys
from pathlib import Path
from unittest.mock import patch
gate = runpy.run_path(sys.argv[1])
read = Path.read_bytes
def policy(p):
    if str(p) == '/etc/codex/requirements.toml':
        return gate['supervisor'].POLICY
    return read(p)
with patch.object(Path, 'read_bytes', policy):
    gate['run'](['serve', '--host', '127.0.0.1'])
"""
        with subprocess.Popen([sys.executable, "-I", "-B", "-c", code, self.gate], env=self.env,
                              stdout=subprocess.PIPE, text=True) as child:
            out, _ = child.communicate(timeout=10)
            self.assertEqual(child.returncode, 0)
            self.assertEqual(int(out), child.pid)
        self.assertEqual(self.ledger.read_text(), "axiom-m12d3-v1\n")


if __name__ == "__main__":
    unittest.main()
