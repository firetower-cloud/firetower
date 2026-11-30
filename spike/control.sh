#!/bin/sh
set -e
dropdb -U firetower --if-exists control
createdb -U firetower control
psql -v ON_ERROR_STOP=1 -U firetower -d control -q -c 'create extension if not exists ltree with schema public'
sed 's/org_tpl/org0050/g' /tpl.sql | psql -v ON_ERROR_STOP=1 -U firetower -d control -q
echo "--- control db: 1 schema, same 61 tables ---"
psql -U firetower -d control -tAc "select 'tables=' || count(*) from pg_tables where schemaname='org0050'"
psql -U firetower -d control -tAc "select 'pg_class_rows=' || count(*) from pg_class"
psql -U firetower -d control -tAc "select 'catalog=' || pg_size_pretty(sum(pg_total_relation_size(c.oid))) from pg_class c join pg_namespace n on n.oid=c.relnamespace where n.nspname='pg_catalog'"
psql -U firetower -d control -tAc "select 'db=' || pg_size_pretty(pg_database_size('control'))"
echo "cold planning, 5 fresh backends:"
for i in 1 2 3 4 5; do psql -U firetower -d control -f /plan_bench.sql 2>/dev/null | grep -i 'Planning Time'; done
