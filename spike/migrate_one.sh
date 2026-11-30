#!/bin/sh
# Apply every control-plane migration into one schema, the way sqlx would:
# CREATE SCHEMA, SET search_path TO <schema>, public, then each file in order.
set -e
S="$1"
psql -v ON_ERROR_STOP=1 -U firetower -d firetower -q -c "CREATE SCHEMA IF NOT EXISTS \"$S\""
for f in $(ls /migrations/*.sql | sort); do
  psql -v ON_ERROR_STOP=1 -U firetower -d firetower -q \
    -c "SET search_path TO \"$S\", public" -f "$f" >/dev/null
done
