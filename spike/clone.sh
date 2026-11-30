#!/bin/sh
# Clone the template schema N times by replaying its DDL with the schema name
# swapped. Same end state as running the migrations, far faster to reach 1000.
set -e
FROM=$1; TO=$2; PREFIX=$3
i=$FROM
while [ "$i" -le "$TO" ]; do
  S="${PREFIX}$(printf %04d $i)"
  sed "s/org_tpl/$S/g" /tpl.sql > /tmp/one.sql
  psql -v ON_ERROR_STOP=1 -U firetower -d firetower -q -f /tmp/one.sql >/dev/null 2>&1
  i=$((i+1))
done
