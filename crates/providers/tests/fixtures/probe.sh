#!/bin/sh
# Keep the launcher alive while Python runs as its child.
python3 probe.py "$@"
exit $?
