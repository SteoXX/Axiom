#!/usr/bin/env python3
"""Create synthetic Git repositories and check committed .NET candidates offline."""

import argparse
from contextlib import closing, contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError
from urllib.request import build_opener, ProxyHandler


FIXTURE = Path(__file__).with_name("fixture")
CATALOG = "contract/catalog.json"
SOURCE = "contract/source.txt"
TEMPLATE = "contract/v2-template.json"
ROUTE = "/catalog"
FILTER = "--only-in-stock"
FILTERED_ROUTE = "/catalog?onlyInStock=true"
HTTP = build_opener(ProxyHandler({}))
GIT_ENV = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
GIT_ENV.update(
    GIT_CONFIG_GLOBAL=os.devnull,
    GIT_CONFIG_NOSYSTEM="1",
    GIT_AUTHOR_DATE="2020-01-01T00:00:00Z",
    GIT_COMMITTER_DATE="2020-01-01T00:00:00Z",
)
STOCK = [{"id": "available", "inStock": True}, {"id": "sold-out", "inStock": False}]
OTHER_STOCK = [{"id": "unrelated", "inStock": True}]


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def command(args, *, check=True, **kwargs):
    result = subprocess.run(args, capture_output=True, timeout=120, **kwargs)
    if check and result.returncode:
        raise RuntimeError(
            f"{Path(args[0]).name} exited with {result.returncode}\n"
            f"{result.stdout.decode(errors='replace')}{result.stderr.decode(errors='replace')}"
        )
    return result


def git(repo, *args, check=True):
    return command(
        ["git", "-C", repo, "-c", "user.name=M5 Fixture", "-c",
         "user.email=m5@example.invalid", *args],
        env=GIT_ENV,
        check=check,
    )


def revision(repo, ref="HEAD"):
    return git(repo, "rev-parse", "--verify", ref).stdout.decode().strip()


def clean_revision(repo):
    files = git(repo, "ls-files", "-v", "-z").stdout.split(b"\0")
    require(all(item.startswith(b"H ") for item in files if item),
            "The fixture cannot verify hidden index entries")
    require(not git(repo, "status", "--porcelain", "--untracked-files=all", "--ignored").stdout,
            "The fixture check requires a clean committed candidate")
    return revision(repo)


def commit(repo, message):
    git(repo, "add", ".")
    git(repo, "commit", "-m", message)
    return revision(repo)


def contract(version):
    return (FIXTURE / f"catalog-v{version}.json").read_bytes()


def init(root):
    root.mkdir(mode=0o700)
    revisions = {}
    for name in ("backend", "client", "sibling"):
        role = "backend" if name == "sibling" else name
        repo = root / name
        shutil.copytree(FIXTURE / "common", repo)
        shutil.copytree(FIXTURE / role, repo, dirs_exist_ok=True)
        (repo / ".gitignore").write_text("bin/\nobj/\n", encoding="utf-8")
        (repo / CATALOG).parent.mkdir()
        (repo / CATALOG).write_bytes(contract(1))
        if name == "backend":
            (repo / TEMPLATE).write_bytes(contract(2))
        (repo / "release-note.txt").write_text(f"{name} baseline\n", encoding="utf-8")
        git(repo, "init", "--initial-branch=main", "--object-format=sha1", "--template=")
        revisions[name] = commit(repo, f"Seed {name} v1")
    return revisions


def check_contract(repo, version):
    data = git(repo, "show", f"HEAD:{CATALOG}").stdout
    require(data == contract(version), f"Expected frozen v{version} contract bytes")
    return hashlib.sha256(data).hexdigest()


def check_source(client, backend=None, backend_head=None):
    raw = git(client, "show", f"HEAD:{SOURCE}").stdout.decode().strip()
    require(re.fullmatch(r"[a-f0-9]{40}", raw), "Expected a full contract-provider commit SHA")
    if backend is not None:
        require(git(backend, "merge-base", "--is-ancestor", raw, backend_head, check=False).returncode == 0,
                "The contract provider commit is absent from the backend candidate")
        old_contract = git(backend, "show", f"{raw}:{CATALOG}").stdout
        require(old_contract == contract(2), "The pinned commit does not contain the v2 contract")
        # A is the contract-only first child of the synthetic v1 root.
        # A later reintroduction of identical bytes must never replace A.
        history = git(backend, "rev-list", "--first-parent", "--reverse", backend_head)
        lineage = history.stdout.decode().splitlines()
        require(len(lineage) >= 2 and raw == lineage[1],
                "The client did not pin the original contract commit")
        require(git(backend, "show", "-s", "--format=%P", raw).stdout.decode().strip() == lineage[0]
                and git(backend, "diff", "--name-only", lineage[0], raw).stdout.splitlines()
                == [CATALOG.encode()], "Expected a contract-only first commit")
        parent_contract = git(backend, "show", f"{raw}^:{CATALOG}").stdout
        require(parent_contract == contract(1), "The client did not pin the v1 to v2 contract commit")
    return raw


def app_env(output):
    output.mkdir()
    for name in ("cli", "packages", "tmp"):
        (output / name).mkdir()
    return dict(
        os.environ,
        DOTNET_CLI_HOME=str(output / "cli"),
        DOTNET_CLI_TELEMETRY_OPTOUT="1",
        DOTNET_NOLOGO="1",
        DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE="true",
        NUGET_PACKAGES=str(output / "packages"),
        TMPDIR=str(output / "tmp"),
    )


def build(repo, role, output):
    env = app_env(output)
    artifacts = output / "artifacts"
    command(["dotnet", "build", f"{role}.csproj", "--artifacts-path", artifacts,
             f"-p:RestoreConfigFile={repo / 'NuGet.Config'}", "--disable-build-servers"],
            env=env, cwd=repo)
    return artifacts / "bin" / role / "debug" / f"{role}.dll", env


@contextmanager
def backend_service(repo, output, stock):
    dll, env = build(repo, "Backend", output)
    db = output / "catalog.sqlite3"
    address = output / "address.txt"
    with closing(sqlite3.connect(db)) as connection, connection:
        connection.execute("CREATE TABLE catalog (id TEXT PRIMARY KEY, in_stock INTEGER NOT NULL)")
        connection.executemany("INSERT INTO catalog VALUES (?, ?)",
                               ((item["id"], item["inStock"]) for item in stock))
    env.update(M5_CATALOG_DB=str(db), M5_ADDRESS_FILE=str(address))
    with (output / "server.log").open("wb") as log:
        process = subprocess.Popen(
            ["dotnet", dll, "--urls", "http://127.0.0.1:0"],
            cwd=output, env=env, stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline and process.poll() is None:
                if address.exists():
                    url = address.read_text()
                    if re.fullmatch(r"http://127\.0\.0\.1:[1-9][0-9]*", url):
                        yield url
                        return
                time.sleep(0.02)
            raise RuntimeError(f"Backend failed to start\n{(output / 'server.log').read_text()}")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


def request(url, route, digest):
    with HTTP.open(url + route, timeout=10) as response:
        require(response.headers.get("X-Catalog-Contract") == digest, "Backend contract digest mismatch")
        return json.load(response)


def check_backend(url, digest, version, stock=STOCK):
    require(request(url, ROUTE, digest) == stock, "Unfiltered catalog differs from the seed")
    if version == 2:
        require(request(url, FILTERED_ROUTE, digest) == [item for item in stock if item["inStock"]],
                "Stock filter returned unexpected items")
        require(request(url, ROUTE + "?onlyInStock=false", digest) == stock,
                "False must retain all catalog items")
        try:
            request(url, ROUTE + "?onlyInStock=invalid", digest)
        except HTTPError as error:
            require(error.code == 400, "Invalid filter must return HTTP 400")
            error.close()
        else:
            raise RuntimeError("Invalid filter was accepted")


def sibling_failure(url, digest):
    check_backend(url, digest, 1, OTHER_STOCK)
    try:
        check_backend(url, digest, 1)
    except RuntimeError as error:
        require(str(error) == "Unfiltered catalog differs from the seed",
                "The unrelated check failed in an unexpected way")
        return "intentional unrelated verification failure"
    raise RuntimeError("The unrelated project unexpectedly passed")


def check_sibling(repo):
    head = clean_revision(repo)
    digest = check_contract(repo, 1)
    with tempfile.TemporaryDirectory(prefix="axiom-m5-sibling-") as directory:
        with backend_service(repo, Path(directory) / "sibling", OTHER_STOCK) as url:
            reason = sibling_failure(url, digest)
    require(clean_revision(repo) == head, "The unrelated candidate changed while checking")
    return {"check": "sibling", "result": "expected failure", "candidate": head, "reason": reason}


def client_call(app, url, filtered=False, *, check=True):
    dll, env = app
    args = ["dotnet", dll, url]
    if filtered:
        args.append(FILTER)
    return command(args, env=env, cwd=dll.parent, check=check)


def check_client(app, url, version, stock=STOCK):
    require(json.loads(client_call(app, url).stdout) == stock, "Client omitted unfiltered items")
    if version == 2:
        require(json.loads(client_call(app, url, filtered=True).stdout)
                == [item for item in stock if item["inStock"]], "Client showed unexpected items")


@contextmanager
def stub_service(digest):
    requests = []

    class Stub(BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("X-Catalog-Contract", "different" if self.server.mismatch else digest)
            self.end_headers()
            stock = STOCK[:1] if self.path == FILTERED_ROUTE else STOCK
            self.wfile.write(json.dumps(stock).encode())

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Stub) as server:
        server.mismatch = False
        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", server, requests
        finally:
            server.shutdown()
            worker.join(timeout=5)


def check_mismatch(failure):
    require(failure.returncode != 0 and b"different catalog contract" in failure.stderr.lower(),
            "Client did not report a mismatched runtime contract")


def checked(kind, repos, version=2):
    heads = {role: clean_revision(repo) for role, repo in repos.items()}
    digests = {role: check_contract(repo, version) for role, repo in repos.items()}
    source = None
    if version == 2 and "client" in repos:
        source = check_source(repos["client"], repos.get("backend"), heads.get("backend"))

    with tempfile.TemporaryDirectory(prefix="axiom-m5-check-") as directory:
        output = Path(directory)
        if kind == "client":
            app = build(repos["client"], "Client", output / "client")
            with stub_service(digests["client"]) as (url, stub, requests):
                check_client(app, url, version)
                require(requests == ([ROUTE] if version == 1 else [ROUTE, FILTERED_ROUTE]),
                        "Client did not send the agreed request")
                stub.mismatch = True
                for filtered in ([False, True] if version == 2 else [False]):
                    failure = client_call(app, url, filtered, check=False)
                    check_mismatch(failure)
        else:
            with backend_service(repos["backend"], output / "backend", STOCK) as url:
                check_backend(url, digests["backend"], version)
                if kind == "integrated":
                    app = build(repos["client"], "Client", output / "client")
                    check_client(app, url, version)

    require(heads == {role: clean_revision(repo) for role, repo in repos.items()},
            "The candidate vector changed while checking")
    return {
        "check": kind,
        "candidate": heads,
        "contract_sha256": digests,
        "contract_source": source,
        "result": "pass",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="action", required=True)
    seed = subparsers.add_parser("init")
    seed.add_argument("directory", type=Path)
    sibling = subparsers.add_parser("sibling")
    sibling.add_argument("repository", type=Path)
    for name in ("backend", "client", "integrated"):
        check = subparsers.add_parser(name)
        check.add_argument("repository", type=Path)
        if name == "integrated":
            check.add_argument("client_repository", type=Path)
        check.add_argument("--version", type=int, choices=(1, 2), default=2)
    args = parser.parse_args()
    if args.action == "init":
        result = init(args.directory.resolve())
    elif args.action == "sibling":
        print(json.dumps(check_sibling(args.repository.resolve()), indent=2))
        raise SystemExit(1)
    else:
        roles = {"client": args.repository.resolve()} if args.action == "client" else {
            "backend": args.repository.resolve()
        }
        if args.action == "integrated":
            roles["client"] = args.client_repository.resolve()
        result = checked(args.action, roles, args.version)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
