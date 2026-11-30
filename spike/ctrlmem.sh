#!/bin/sh
( cat /plan_bench.sql; echo "SELECT pg_sleep(20);" ) | psql -U firetower -d control -q >/dev/null 2>&1 &
sleep 6
psql -U firetower -d control -tAc "select 'control_db_per_backend_bytes=' || round(avg(total))::text from (select pid, sum(used_bytes) total from pg_stat_activity a, lateral pg_get_backend_memory_contexts() m where a.backend_type='client backend' and a.datname='control' group by pid) s"
wait
