#!/bin/sh
# What N live connections cost when each one is pinned to a different schema
# and has actually touched that schema's tables — which is the state a
# pool-per-tenant design leaves them in.
K=${1:-100}
echo "--- before: $(ps -o rss= -C postgres 2>/dev/null | awk '{s+=$1} END {print s/1024 " MB RSS across " NR " backends"}') ---"
i=1
while [ "$i" -le "$K" ]; do
  S="org$(printf %04d $(( (i % 1000) + 1 )))"
  (
    printf "SET search_path TO %s, public;\n" "$S"
    cat /plan_bench.sql | grep -v "^SET search_path"
    printf "SELECT pg_sleep(60);\n"
  ) | psql -U firetower -d firetower -q >/dev/null 2>&1 &
  i=$((i+1))
done
sleep 12
echo "--- with $K connections, each warmed on its own schema ---"
ps -o rss= -C postgres 2>/dev/null | awk '{s+=$1} END {print "  total postgres RSS: " s/1024 " MB across " NR " processes"}'
psql -U firetower -d firetower -tAc "select 'backends=' || count(*) from pg_stat_activity where backend_type='client backend'"
psql -U firetower -d firetower -tAc "
  select 'per_backend_private_bytes_avg=' || round(avg(total))::text
    from (select pid, sum(used_bytes) as total
            from pg_stat_activity a, lateral pg_get_backend_memory_contexts() m
           where a.backend_type='client backend' group by pid) s" 2>/dev/null \
 || psql -U firetower -d firetower -tAc "select 'own_backend_used_bytes=' || sum(used_bytes) from pg_backend_memory_contexts"
wait
