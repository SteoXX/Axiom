"""Offline checks for the Git-only gates and schedule input."""

import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
import unittest
import uuid

from fixture import CATALOG, SOURCE, check_mismatch, check_source, commit, contract, git, init
from schedule_input import command, sample


SCRIPTS = Path(__file__).resolve().parent
CLIENT_KEY = "AXIOM_REPO_11111111_2222_4333_8444_555555555555"
OTHER_KEY = "AXIOM_REPO_22222222_3333_4444_8555_666666666666"
PROJECT = uuid.UUID("33333333-4444-4555-8666-777777777777")


class FixtureTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="axiom-m5-unit-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / "fixture repos"
        init(self.root)
        self.backend = self.root / "backend"
        self.client = self.root / "client"
        self.sibling = self.root / "sibling"
        self.scripts = Path(temporary.name) / "check's scripts"
        self.scripts.mkdir()
        for file in ("verify.py", "fixture.py"):
            shutil.copyfile(SCRIPTS / file, self.scripts / file)
        shutil.copytree(SCRIPTS / "fixture", self.scripts / "fixture")
        self.wrapper = self.scripts / "verify.py"

    def run_check(self, role, checkout, **bindings):
        env = {key: value for key, value in os.environ.items() if not key.startswith("AXIOM_REPO_")}
        return subprocess.run(
            shlex.split(command(self.wrapper, role)),
            cwd=checkout,
            env=env | bindings,
            capture_output=True,
            text=True,
            timeout=10,
        )

    def test_schedule_keeps_the_common_brief_and_registers_exact_argv_and_write_paths(self):
        result = sample(self.root, self.wrapper, PROJECT)
        self.assertEqual(result["brief"].encode("utf-8"), (SCRIPTS / "BRIEF.md").read_bytes())
        self.assertEqual(len(result["criteria"]), 4)
        self.assertEqual(str(PROJECT), result["t3"])
        backend, client = result["repositories"]
        for repo, root, roles, paths in (
            (backend, self.backend, ["contract", "backend", "integrated"], [CATALOG, "Program.cs"]),
            (client, self.client, ["client"], ["Program.cs", CATALOG, SOURCE]),
        ):
            self.assertEqual(repo["path"], str(root.resolve()))
            self.assertEqual(repo["write"], paths)
            self.assertEqual([shlex.split(text) for text in repo["checks"]], [
                ["python3", "-B", str(self.wrapper), role] for role in roles
            ])
        with self.assertRaisesRegex(ValueError, "cannot be registered"):
            command(self.wrapper.with_name("bad\nname.py"), "contract")

    def test_contract_wrapper_checks_committed_bytes_from_a_detached_checkout(self):
        (self.backend / CATALOG).write_bytes(contract(2))
        head = commit(self.backend, "Publish the frozen contract")
        git(self.backend, "checkout", "--detach", head)
        result = self.run_check("contract", self.backend)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["candidate"], {"backend": head})

    def test_integrated_wrapper_requires_exactly_one_detached_registered_client(self):
        git(self.backend, "checkout", "--detach")
        git(self.client, "checkout", "--detach")
        git(self.sibling, "checkout", "--detach")
        result = self.run_check("integrated", self.backend, **{OTHER_KEY: str(self.sibling)})
        self.assertEqual(result.returncode, 2)
        self.assertIn("requires exactly one registered client checkout", result.stderr)

        git(self.sibling, "mv", "Backend.csproj", "Client.csproj")
        commit(self.sibling, "Add a second committed client marker")
        result = self.run_check(
            "integrated", self.backend, **{CLIENT_KEY: str(self.client), OTHER_KEY: str(self.sibling)}
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("requires exactly one registered client checkout", result.stderr)

    def test_integrated_wrapper_rejects_dirty_client_with_clean_backend(self):
        (self.client / "Program.cs").write_text("uncommitted source", encoding="utf-8")
        result = self.run_check("integrated", self.backend, **{CLIENT_KEY: str(self.client)})
        self.assertEqual(result.returncode, 2)
        self.assertIn("requires a clean committed candidate", result.stderr)

    def test_same_bytes_at_a_later_commit_do_not_replace_the_source_pin(self):
        for version in (2, 1, 2):
            (self.backend / CATALOG).write_bytes(contract(version))
            head = commit(self.backend, f"Use v{version}")
        (self.client / SOURCE).write_text(head + "\n")
        commit(self.client, "Pin the later transition")
        with self.assertRaisesRegex(RuntimeError, "original contract commit"):
            check_source(self.client, self.backend, head)

    def test_hidden_index_flags_and_ignored_input_block_receipts(self):
        for flag in ("assume-unchanged", "skip-worktree"):
            git(self.backend, "update-index", "--" + flag, "Program.cs")
            source = self.backend / "Program.cs"
            original = source.read_bytes()
            source.write_text("hidden edit")
            result = self.run_check("contract", self.backend)
            self.assertEqual(result.returncode, 2)
            self.assertIn("hidden index entries", result.stderr)
            source.write_bytes(original)
            git(self.backend, "update-index", "--no-" + flag, "Program.cs")
        (self.backend / "obj").mkdir()
        (self.backend / "obj" / "hidden").write_text("extra input")
        self.assertIn("clean committed candidate", self.run_check("contract", self.backend).stderr)

    def test_unrelated_errors_do_not_pass_the_mismatch_check(self):
        with self.assertRaisesRegex(RuntimeError, "mismatched runtime contract"):
            check_mismatch(subprocess.CompletedProcess([], 1, stderr=b"connection refused"))
        check_mismatch(subprocess.CompletedProcess([], 2, stderr=b"Different catalog contract"))

    def test_wrappers_reject_dirty_candidates_before_build_or_serve(self):
        for repo in (self.backend, self.client, self.sibling):
            git(repo, "checkout", "--detach")
            (repo / "untracked.txt").write_text("uncommitted input", encoding="utf-8")
        for role, repo in (
            ("contract", self.backend), ("backend", self.backend), ("client", self.client),
            ("integrated", self.backend), ("sibling", self.sibling),
        ):
            with self.subTest(role=role):
                result = self.run_check(role, repo, **{CLIENT_KEY: str(self.client)})
                self.assertEqual(result.returncode, 2)
                self.assertIn("requires a clean committed candidate", result.stderr)


if __name__ == "__main__":
    unittest.main()
