#!/usr/bin/env bash
# Module boundary check (spec §4.1, PROMPT "Rules"): a module's SQL may only name its own schema.
# The crate graph already stops modules from reaching into each other's adapters; this catches
# cross-schema SQL, which the compiler cannot see.
set -euo pipefail
cd "$(dirname "$0")/.."
modules=(accounts catalog learning assessment gamification certificates billing community notifications admin classroom live)
status=0
for module in "${modules[@]}"; do
  dir="crates/$module"
  [ -d "$dir" ] || continue
  for other in "${modules[@]}"; do
    [ "$other" = "$module" ] && continue
    # schema-qualified table names such as `catalog.courses` inside SQL strings and migrations
    if grep -RInE "\\b(FROM|JOIN|INTO|UPDATE|TABLE|REFERENCES)\\s+${other}\\.[a-z_]+" \
        --include='*.rs' --include='*.sql' "$dir" ; then
      echo "boundary violation: $module uses schema $other" >&2
      status=1
    fi
  done
done
exit $status
