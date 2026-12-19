"""Own the foreground test server through readiness, failure and shutdown."""
from contextlib import contextmanager
import os
from pathlib import Path
import re
import selectors
import subprocess
import time


def ready(pipe, timeout):
    deadline = time.monotonic() + timeout
    output = bytearray()
    with selectors.DefaultSelector() as selector:
        selector.register(pipe, selectors.EVENT_READ)
        while len(output) < 65536 and selector.select(max(0, deadline - time.monotonic())):
            block = os.read(pipe.fileno(), 4096)
            if not block:
                break
            output.extend(block)
            match = re.search(rb"Now listening on: (http://127[.]0[.]0[.]1:[0-9]+)\r?\n", output)
            if match:
                return match[1].decode("ascii")
    raise RuntimeError("No loopback startup confirmation within the time and output limits")


@contextmanager
def serve(checkout, database):
    with subprocess.Popen(["dotnet", "bin/Debug/net10.0/Expenses.dll", "--urls", "http://127.0.0.1:0"],
                          cwd=Path(checkout) / "src",
                          env={**os.environ, "EXPENSE_DB": str(database),
                               "Logging__LogLevel__Microsoft.AspNetCore": "Warning"},
                          stdout=subprocess.PIPE) as app:
        try:
            yield ready(app.stdout, 20)
        finally:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait()
