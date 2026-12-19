"""Foreground regression check for the original application."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
from urllib.request import urlopen


def check():
    subprocess.run(["dotnet", "build", "src", "--disable-build-servers", "-v:q"], check=True)
    with tempfile.TemporaryDirectory() as work:
        env = dict(os.environ, EXPENSE_DB=str(Path(work) / "check.db"))
        with subprocess.Popen(["dotnet", "bin/Debug/net10.0/Expenses.dll", "--urls", "http://127.0.0.1:0"],
                              cwd="src", env=env, stdout=subprocess.PIPE, text=True) as server:
            try:
                url = next(line.split()[-1] for line in server.stdout if "Now listening on:" in line)
                with urlopen(url + "/health", timeout=5) as response:
                    assert json.load(response)["status"] == "ready"
                with urlopen(url + "/api/expenses", timeout=5) as response:
                    report = json.load(response)
                    assert [row["id"] for row in report["items"]] == [1, 2, 3, 4, 5]
                    assert report["totalCents"] == 6065
                with urlopen(url, timeout=5) as response:
                    assert b"Expenses" in response.read()
            finally:
                server.terminate()
                server.wait(timeout=10)
    print("PASS health, expense history, total and homepage")


if __name__ == "__main__":
    check()
