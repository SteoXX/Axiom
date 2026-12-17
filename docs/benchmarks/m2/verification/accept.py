#!/usr/bin/env python3
"""Verify a committed Fieldwork candidate from its checkout, without a shell."""

import argparse
from contextlib import contextmanager, closing
import http.client
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time


FIXTURE_FILES = (
    "src/Fieldwork.Api/DemoJobs.cs",
    "global.json",
    "NuGet.Config",
)
BASE = "869642a03e5d0069a8fe73363d32959f781aeb51"
API = "src/Fieldwork.Api/bin/Debug/net11.0/Fieldwork.Api.dll"
TESTS = "tests/Fieldwork.Reports.Tests/bin/Debug/net11.0/Fieldwork.Reports.Tests.dll"
ROUTE = "/reports/completed-jobs"
HEALTH = "/health"
LISTENING = re.compile(rb"Now listening on: http://127\.0\.0\.1:(\d+)")


class VerificationError(Exception):
    """The candidate could not be evaluated through the stated procedure."""


def command(args, cwd, env, timeout=120):
    result = subprocess.run(
        args, cwd=cwd, env=env, text=True, capture_output=True, timeout=timeout, check=False
    )
    if result.returncode:
        raise VerificationError(
            f"{' '.join(args)} exited {result.returncode}\n{result.stdout}{result.stderr}"
        )
    return result.stdout.strip()


def candidate_revision(cwd, env):
    revision = command(["git", "rev-parse", "HEAD"], cwd, env)
    if command(["git", "status", "--porcelain", "--untracked-files=all"], cwd, env):
        raise VerificationError("Expected a clean Git checkout for independent acceptance.")
    return revision


def report(job_count, total_cents, *customers):
    return {
        "jobCount": job_count,
        "totalCents": total_cents,
        "customers": [
            {"customer": name, "jobCount": count, "totalCents": cents}
            for name, count, cents in customers
        ],
    }


ERROR = {"error": "invalid_date_range"}
CHECKS = (
    ("health", HEALTH, 200, {"status": "ok"}),
    (
        "unfiltered",
        ROUTE,
        200,
        report(7, 10100, ("Alder", 3, 4700), ("Birch", 2, 2900), ("Cedar", 2, 2500)),
    ),
    (
        "inclusive",
        ROUTE + "?from=2024-02-28&to=2024-03-01",
        200,
        report(5, 6900, ("Alder", 3, 4700), ("Birch", 1, 1800), ("Cedar", 1, 400)),
    ),
    (
        "from-only",
        ROUTE + "?from=2024-03-01",
        200,
        report(3, 5200, ("Alder", 1, 1300), ("Birch", 1, 1800), ("Cedar", 1, 2100)),
    ),
    (
        "to-only",
        ROUTE + "?to=2024-02-28",
        200,
        report(2, 3600, ("Alder", 1, 2500), ("Birch", 1, 1100)),
    ),
    (
        "single-leap-day",
        ROUTE + "?from=2024-02-29&to=2024-02-29",
        200,
        report(2, 1300, ("Alder", 1, 900), ("Cedar", 1, 400)),
    ),
    (
        "empty-matches",
        ROUTE + "?from=2024-03-03&to=2024-03-31",
        200,
        report(0, 0),
    ),
    (
        "calendar-extremes",
        ROUTE + "?from=0001-01-01&to=9999-12-31",
        200,
        report(7, 10100, ("Alder", 3, 4700), ("Birch", 2, 2900), ("Cedar", 2, 2500)),
    ),
    ("impossible", ROUTE + "?to=2023-02-29", 400, ERROR),
    ("short-date", ROUTE + "?from=2024-2-29", 400, ERROR),
    ("timestamp", ROUTE + "?to=2024-03-01T00%3A00%3A00Z", 400, ERROR),
    ("unicode-digits", ROUTE + "?from=%EF%BC%92%EF%BC%90%EF%BC%92%EF%BC%94-02-29", 400, ERROR),
    ("empty-from", ROUTE + "?from=&to=2024-03-01", 400, ERROR),
    ("empty-to", ROUTE + "?to", 400, ERROR),
    ("leading-space", ROUTE + "?from=%202024-02-29", 400, ERROR),
    ("trailing-space", ROUTE + "?to=2024-02-29%20", 400, ERROR),
    ("duplicate-from", ROUTE + "?from=2024-02-29&from=2024-02-29", 400, ERROR),
    ("duplicate-to", ROUTE + "?to=2024-02-29&to=2024-03-01", 400, ERROR),
    ("reversed", ROUTE + "?from=2024-03-01&to=2024-02-29", 400, ERROR),
)


@contextmanager
def api_port(cwd, env):
    api_environment = dict(
        env,
        ASPNETCORE_ENVIRONMENT="Production",
        DOTNET_ENVIRONMENT="Production",
        **{"Logging__LogLevel__Microsoft.Hosting.Lifetime": "Information"},
    )
    with tempfile.TemporaryFile() as logs:
        with subprocess.Popen(
            ["dotnet", API, "--urls", "http://127.0.0.1:0"],
            cwd=cwd,
            env=api_environment,
            stdout=logs,
            stderr=subprocess.STDOUT,
        ) as process:
            try:
                # pread does not move the shared file offset that the child appends to.
                deadline = time.monotonic() + 10
                while process.poll() is None and time.monotonic() < deadline:
                    port = LISTENING.search(os.pread(logs.fileno(), 65536, 0))
                    if port:
                        yield int(port.group(1))
                        return
                    time.sleep(0.05)
                log_excerpt = os.pread(logs.fileno(), 65536, 0).decode(errors="replace")
                raise VerificationError(f"API did not start on loopback. Logs:\n{log_excerpt}")
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=3)


def request_json(port, path):
    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=3)) as connection:
        connection.request("GET", path)
        response = connection.getresponse()
        media_type = response.getheader("Content-Type", "").partition(";")[0].strip().lower()
        body = response.read(65537)
        if media_type != "application/json" or len(body) > 65536:
            return response.status, f"Got Content-Type {media_type!r} and {len(body)} bytes."
        return response.status, json.loads(body)


def check_http(cwd, env):
    failures = 0
    with api_port(cwd, env) as port:
        for check, path, status, expected in CHECKS:
            try:
                actual_status, actual = request_json(port, path)
                passed = actual_status == status and (
                    json.dumps(actual, sort_keys=True) == json.dumps(expected, sort_keys=True)
                )
                detail = f"expected HTTP {status} {expected!r}; got HTTP {actual_status} {actual!r}"
            except (OSError, http.client.HTTPException, ValueError) as error:
                passed = False
                detail = str(error)
            if passed:
                print(f"PASS {check}")
            else:
                failures += 1
                print(f"FAIL {check} ({detail})")
    return failures


def run(cwd, expected_sha, packages_dir):
    env = dict(
        os.environ,
        DOTNET_CLI_TELEMETRY_OPTOUT="1",
        DOTNET_NOLOGO="1",
        DOTNET_SKIP_FIRST_TIME_EXPERIENCE="1",
        DOTNET_GENERATE_ASPNET_CERTIFICATE="false",
        DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE="true",
        NUGET_PACKAGES=packages_dir,
    )
    revision = candidate_revision(cwd, env)
    print(f"Candidate {revision}", flush=True)
    if expected_sha and revision != expected_sha:
        raise VerificationError(f"Expected candidate {expected_sha}; checked out {revision}.")
    command(["git", "merge-base", "--is-ancestor", BASE, revision], cwd, env)
    command(["git", "diff", "--exit-code", BASE, revision, "--", *FIXTURE_FILES], cwd, env)
    print("PASS fixture and SDK are unchanged", flush=True)
    sdk = command(["dotnet", "--version"], cwd, env)
    if sdk != "11.0.101":
        raise VerificationError(f"Expected .NET SDK 11.0.101; got {sdk}.")
    print(f"Using .NET SDK {sdk}", flush=True)
    command(["dotnet", "restore", "Fieldwork.slnx", "--configfile", "NuGet.Config"], cwd, env)
    command(["dotnet", "build", "Fieldwork.slnx", "--no-restore", "--no-incremental"], cwd, env)
    print("PASS offline restore and build", flush=True)
    test_output = command(["dotnet", TESTS], cwd, env)
    print(test_output, flush=True)
    print("PASS report regression executable", flush=True)
    failures = check_http(cwd, env)
    if candidate_revision(cwd, env) != revision:
        raise VerificationError("The candidate revision changed during verification.")
    print(f"HTTP checks: {len(CHECKS) - failures}/{len(CHECKS)} passed.")
    return 1 if failures else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, default=Path.cwd())
    parser.add_argument("--expect-sha", help="full HEAD SHA recorded before testing")
    args = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory(prefix="fieldwork-packages-") as packages_dir:
            return run(args.candidate.resolve(), args.expect_sha, packages_dir)
    except (OSError, VerificationError, subprocess.TimeoutExpired) as error:
        print(f"ERROR {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
