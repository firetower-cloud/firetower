#!/bin/sh
# What "count the sessions in every organisation" costs under schema-per-tenant:
# a UNION ALL across N schemas, built on the fly.
N=${1:-300}
psql -U firetower -d firetower -tAc "
  SELECT string_agg(format('SELECT %L AS org, count(*) AS n FROM %I.sessions', nspname, nspname), E'\nUNION ALL\n')
    FROM (SELECT nspname FROM pg_namespace WHERE nspname LIKE 'org0%' ORDER BY nspname LIMIT $N) s" > /tmp/cross.sql
echo "statement is $(wc -c < /tmp/cross.sql) bytes over $N schemas"
echo "EXPLAIN (ANALYZE, TIMING OFF, COSTS OFF) $(cat /tmp/cross.sql)" > /tmp/cross_explain.sql
psql -U firetower -d firetower -f /tmp/cross_explain.sql 2>&1 | grep -iE "Planning Time|Execution Time"
echo "wall clock, three runs:"
for i in 1 2 3; do
  /usr/bin/time -f "  %e s" psql -U firetower -d firetower -tAc "$(cat /tmp/cross.sql)" > /dev/null 2>/tmp/t; cat /tmp/t
done
