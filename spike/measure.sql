\timing off
\pset format unaligned
\pset tuples_only on
select 'schemas=' || count(*) from information_schema.schemata where schema_name like 'org%';
select 'pg_class_rows=' || count(*) from pg_class;
select 'pg_attribute_rows=' || count(*) from pg_attribute;
select 'pg_depend_rows=' || count(*) from pg_depend;
select 'catalog_bytes=' || sum(pg_total_relation_size(c.oid))
  from pg_class c join pg_namespace n on n.oid=c.relnamespace
  where n.nspname='pg_catalog' and c.relkind in ('r','i','t');
select 'catalog_pretty=' || pg_size_pretty(sum(pg_total_relation_size(c.oid)))
  from pg_class c join pg_namespace n on n.oid=c.relnamespace
  where n.nspname='pg_catalog' and c.relkind in ('r','i','t');
select 'db_bytes=' || pg_database_size('firetower');
select 'db_pretty=' || pg_size_pretty(pg_database_size('firetower'));
