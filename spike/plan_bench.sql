\pset format unaligned
\pset tuples_only on
-- The scheduler's real due-triggers query, five relations, resolved through
-- search_path. Planning time is what we are after, not execution.
SET search_path TO org0050, public;
EXPLAIN (ANALYZE, TIMING OFF, SUMMARY ON, COSTS OFF)
SELECT t.id AS trigger_id, t.schedule_id, t.kind, t.config, t.next_fire_at,
       s.owner_id, s.revision,
       EXISTS (SELECT 1 FROM schedule_runs r
                LEFT JOIN sessions x ON x.id = r.session_id
                WHERE r.schedule_id = s.id
                  AND (r.state = 'claimed'
                    OR (r.state = 'running' AND x.status IN ('Starting','Working')))) AS busy
  FROM schedule_triggers t
  JOIN schedules s ON s.id = t.schedule_id
 WHERE t.enabled AND s.active AND s.approved_at IS NOT NULL
   AND t.next_fire_at IS NOT NULL AND t.next_fire_at <= now()
 ORDER BY t.next_fire_at LIMIT 50;
