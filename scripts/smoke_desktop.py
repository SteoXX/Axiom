"""Launch the built desktop and require both a WebView layout result and a clean exit."""

import argparse
import os
import platform
from pathlib import Path
import subprocess
import tempfile


TIMEOUT_SECONDS = 30


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("platform", help="expected Rust OS/architecture, e.g. linux/x86_64")
    args = parser.parse_args()

    print(
        f"Desktop smoke on {platform.system()} {platform.release()} {platform.machine()}",
        flush=True,
    )
    with tempfile.TemporaryDirectory() as workdir, tempfile.TemporaryFile() as logs:
        try:
            result = subprocess.run(
                [args.executable.resolve()],
                cwd=workdir,
                env={**os.environ, "AXIOM_DESKTOP_SMOKE": "1", "RUST_BACKTRACE": "1"},
                stdin=subprocess.DEVNULL,
                stdout=logs,
                stderr=subprocess.STDOUT,
                timeout=TIMEOUT_SECONDS,
            )
        except subprocess.TimeoutExpired:
            raise SystemExit(f"Desktop did not exit within {TIMEOUT_SECONDS} seconds") from None
        except OSError as error:
            raise SystemExit(f"Could not launch the desktop: {error}") from None
        finally:
            logs.seek(0)
            output = logs.read().decode("utf-8", errors="replace")
            print(output, end="", flush=True)
        if result.returncode != 0:
            raise SystemExit(f"Desktop exited with status {result.returncode}")
        marker = f"AXIOM_SMOKE_RENDERED {args.platform} "
        if not any(line.startswith(marker) for line in output.splitlines()):
            raise SystemExit(f"Desktop produced no WebView layout result for {args.platform}")

    print("Desktop rendered the workspace heading and exited with status 0")


if __name__ == "__main__":
    main()
