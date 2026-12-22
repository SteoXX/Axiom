#!/usr/bin/env python3
"""Replay the same offline context fixtures on M12F.2 and this checkout (Unix)."""
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BASE = "55803f51077a16f8cc541d6ff72f366e48297585"
GROUPED = Path("crates/providers/src/threads/feature/criteria_tests.rs")
RECOVERY = Path(
    "crates/infrastructure/tests/review_tests/graph/inspection/reported/promotion/recovery.rs"
)


def fixtures(checkout, target, replay, baseline=False):
    env = os.environ | {
        "CARGO_TARGET_DIR": str(target),
        "CARGO_NET_OFFLINE": "true",
        "CARGO_PROFILE_DEV_DEBUG": "0",
        "CARGO_PROFILE_TEST_DEBUG": "0",
        "CARGO_INCREMENTAL": "0",
    }
    env.pop("AXIOM_M12F3_BASELINE", None)
    if baseline:
        env["AXIOM_M12F3_BASELINE"] = "1"
    env["AXIOM_M12F3_CONTEXT_FIXTURE"] = str(replay)
    for package, target_flag, test in [
        (
            "axiom-infrastructure",
            ["--test", "planning"],
            "three_defects_retain_history_through_regression_and_independent_review",
        ),
        ("axiom-providers", ["--lib"], "compare_context_on_adapter_stdin"),
        ("axiom-providers", ["--lib"], "sol_high_dispatch_and_recovery_check_the_original_selection"),
    ]:
        result = subprocess.run(
            ["cargo", "test", "--locked", "-p", package, *target_flag, test, "--", "--nocapture"],
            cwd=checkout,
            env=env,
            text=True,
            stdout=subprocess.PIPE,
            check=False,
        )
        lines = [line for line in result.stdout.splitlines() if line.startswith("CONTEXT ")]
        if result.returncode or not lines:
            raise SystemExit(result.stdout)
        for line in lines:
            print(f"{'baseline' if baseline else 'candidate'} {line}", flush=True)


def add_fixtures(checkout):
    for parent, module in [(GROUPED, "usage"), (RECOVERY, "context_measure")]:
        relative = parent.with_suffix("") / f"{module}.rs"
        file = checkout / relative
        file.parent.mkdir()
        file.write_bytes((ROOT / relative).read_bytes())
        source = checkout / parent
        with source.open("a", encoding="utf-8") as file:
            file.write(f"\nmod {module};\n")
    planner = checkout / "crates/providers/src/threads/planning.rs"
    text = planner.read_text(encoding="utf-8")
    binding = "        g.binding = Some(binding.clone());"
    capture = 'println!("CONTEXT planning bytes={}", fs::read(dir.path().join("prompt")).unwrap().len());'
    if text.count(binding) != 1:
        raise SystemExit("Planning fixture has changed at the pinned baseline")
    planner.write_text(text.replace(binding, binding + "\n        " + capture), encoding="utf-8")
    source = checkout / RECOVERY
    text = source.read_text(encoding="utf-8")
    marker = "    assert_eq!(reviewer.0.starts.get(), 1);"
    if marker not in text:
        raise SystemExit("Recovery fixture has changed at the pinned baseline")
    source.write_text(
        text.replace(marker, "    context_measure::compare([&a, &b, &c], &result);\n" + marker, 1),
        encoding="utf-8",
    )


def main():
    if os.name != "posix":
        raise SystemExit("The capture fixture needs a Unix host and /bin/sh.")
    with tempfile.TemporaryDirectory(prefix="axiom-m12f3-") as directory:
        root = Path(directory)
        baseline = root / "baseline"
        baseline.mkdir()
        archive = root / "baseline.tar"
        subprocess.run(["git", "archive", "--output", str(archive), BASE], cwd=ROOT, check=True)
        with tarfile.open(archive) as tar:
            tar.extractall(baseline, filter="data")
        add_fixtures(baseline)
        fixtures(baseline, root / "target-base", root / "baseline-recovery.json", baseline=True)
        fixtures(
            ROOT,
            Path(os.environ.get("CARGO_TARGET_DIR", root / "target-candidate")).resolve(),
            root / "candidate-recovery.json",
        )


if __name__ == "__main__":
    main()
