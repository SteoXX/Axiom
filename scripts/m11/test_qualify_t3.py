"""Run the original loss, race, route and cap checks against M11 too."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "m8"))
import test_qualify_t3 as historical


class Gate(historical.Gate):
    gate = Path(__file__).with_name("qualify_t3.py").resolve()
    milestone = "M11"

    def test_closed_m8_ledger_is_never_used_for_m11(self):
        old = self.root / "m8.turns"
        old.write_text("axiom-m8-v1\n")
        self.env["AXIOM_M8_LEDGER"] = str(old)
        self.assertEqual(self.invoke(["catalog", "finding"]).returncode, 0)
        self.assertEqual(self.invoke(historical.start()).returncode, 0)
        self.assertIn("1 plan", self.ledger.read_text())
        self.env["AXIOM_M11_LEDGER"] = str(old)
        self.assertNotEqual(self.invoke(historical.start()).returncode, 0)
        self.env.pop("AXIOM_M11_LEDGER")
        self.assertNotEqual(self.invoke(historical.start()).returncode, 0)
        self.assertEqual(old.read_text(), "axiom-m8-v1\n")
        self.assertEqual((self.root / "launches").read_text().splitlines(), ["start"])


if __name__ == "__main__":
    unittest.main()
