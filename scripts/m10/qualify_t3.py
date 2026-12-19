#!/usr/bin/env python3
"""Use the shared guard with a separate M10 ledger. No production defaults."""
import sys
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m8"))
from qualify_t3 import main


if __name__ == "__main__":
    try:
        main(sys.argv[1:], milestone="M10", launcher=__file__)
    except (OSError, KeyError, ValueError, TypeError, RecursionError):
        sys.exit("M10 qualification unavailable. Check the original operation before continuing.")
