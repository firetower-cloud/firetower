#!/bin/sh
# Fresh connection each time: a warm backend caches the relcache, and the
# question is what a pooled connection pays, cold and warm.
echo "--- cold backend (new connection each run) ---"
for i in 1 2 3 4 5; do
  psql -U firetower -d firetower -f /plan_bench.sql 2>/dev/null | grep -i 'Planning Time\|Execution Time' | tr '\n' ' '
  echo
done
echo "--- warm backend (one connection, 5 runs) ---"
{ echo '\pset format unaligned'; echo '\pset tuples_only on'; for i in 1 2 3 4 5; do cat /plan_bench.sql; done; } > /tmp/warm.sql
psql -U firetower -d firetower -f /tmp/warm.sql 2>/dev/null | grep -i 'Planning Time\|Execution Time'
