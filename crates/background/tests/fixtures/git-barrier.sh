#!/bin/sh
# Hold the owner after a real Git effect, before it journals the receipt.
# Other Git processes remain free to inspect the new checkout or commit.
set -eu
PATH="$AXIOM_FIXTURE_PATH"
barrier() {
  if mkdir "$T3CODE_HOME/held-$1" 2>/dev/null; then
    for i in $(seq 1 800); do
      if test -f "$T3CODE_HOME/release-$1"; then return 0; fi
      sleep .01
    done
    exit 1
  fi
}
case "$*" in
  *" --absolute-git-dir")
    # Keep the full response, including the root in the paired ownership query.
    paths=$(git "$@")
    admin=$(printf '%s\n' "$paths" | tail -n 1)
    if test -d "$admin/axiom-$(basename "$PWD")"; then barrier preparing; fi
    printf '%s\n' "$paths";;
  *"update-ref --no-deref refs/heads/axiom/"*)
    git "$@"
    barrier committing;;
  "status --short --branch")
    barrier testing
    exec git "$@";;
  *) exec git "$@";;
esac
