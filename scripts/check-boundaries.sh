#!/usr/bin/env bash
# Module boundary check (spec §4.1, PROMPT "Rules"): a module's SQL may only name its own schema.
# The crate graph already stops modules from reaching into each other's adapters; this catches
# cross-schema SQL, which the compiler cannot see. Only shipped code is checked (`src/` and
# `migrations/`): integration tests may seed other modules' tables as fixtures (D-46).
set -euo pipefail
cd "$(dirname "$0")/.."
modules=(accounts catalog learning assessment gamification certificates billing community notifications admin classroom live labs ctf feedback)
status=0
for module in "${modules[@]}"; do
  dir="crates/$module"
  [ -d "$dir" ] || continue
  for other in "${modules[@]}"; do
    [ "$other" = "$module" ] && continue
    # schema-qualified table names such as `catalog.courses` inside SQL strings and migrations
    paths=()
    for sub in src migrations; do
      [ -d "$dir/$sub" ] && paths+=("$dir/$sub")
    done
    [ ${#paths[@]} -gt 0 ] || continue
    if grep -RInE "\\b(FROM|JOIN|INTO|UPDATE|TABLE|REFERENCES)\\s+${other}\\.[a-z_]+" \
        --include='*.rs' --include='*.sql' "${paths[@]}" ; then
      echo "boundary violation: $module uses schema $other" >&2
      status=1
    fi
  done
done
exit $status
