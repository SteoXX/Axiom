import os
from pathlib import Path
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor

import gate


class Limits(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / 'fake.turns'
        self.permit = self.path.with_suffix('.permit')
        gate.reserve(self.path)

    def test_scoped(self):
        with self.assertRaises(FileExistsError):
            gate.reserve(self.path)
        self.permit.write_text('1 plan')
        with self.assertRaises(ValueError):
            gate.reserve(self.path, 'feature', 'wrong')
        gate.reserve(self.path, 'plan', 'original')
        self.permit.write_text('2 plan')
        with self.assertRaises(ValueError):
            gate.reserve(self.path, 'plan', 'original')
        self.assertEqual(len(self.path.read_text().splitlines()), 2)

    def test_concurrent(self):
        def start(n):
            try:
                gate.reserve(self.path, 'feature', str(n))
                return 1
            except ValueError:
                return 0
        self.permit.write_text('1' + ' feature' * 16)
        with ThreadPoolExecutor(4) as pool:
            self.assertEqual(sum(pool.map(start, range(16))), 14)

    def test_corruption(self):
        self.path.write_text('bad')
        self.permit.write_text('1 plan')
        with self.assertRaises(ValueError):
            gate.reserve(self.path, 'plan', 'original')


if __name__ == '__main__':
    unittest.main()
