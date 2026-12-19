"""Foreground regression check for the original application."""
import json
from pathlib import Path
import subprocess
import tempfile
from urllib.request import urlopen

from serving import serve


def check():
    subprocess.run(["dotnet", "build", "src", "--disable-build-servers", "-v:q"], check=True, timeout=120)
    with tempfile.TemporaryDirectory() as work:
        with serve(".", Path(work) / "check.db") as url:
            with urlopen(url + "/health", timeout=5) as response:
                assert json.load(response)["status"] == "ready"
            with urlopen(url + "/api/expenses", timeout=5) as response:
                report = json.load(response)
                assert [row["id"] for row in report["items"]] == [1, 2, 3, 4, 5]
                assert report["totalCents"] == 6065
            with urlopen(url, timeout=5) as response:
                assert b"Expenses" in response.read()
    print("PASS health, expense history, total and homepage")


if __name__ == "__main__":
    check()
