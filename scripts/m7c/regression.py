"""Post-review reproduction, separate from the preregistered checks."""
from pathlib import Path
import sys
from unittest.mock import Mock

sys.path.insert(0, str(Path.cwd()))
from view import render

spy = Mock(return_value=[])
result = render(spy, [], {'low': '0' * 5000 + '1'})
if result != '<ul></ul>':
    raise AssertionError(result)
spy.assert_called_once_with([], category=None, available=None, low=1, high=None)
print("long zero-padded lower bound PASS")
