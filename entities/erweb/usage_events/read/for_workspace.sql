SELECT kind, unit, sum(units) AS units, count(*) AS events
FROM erweb.usage_events
WHERE org = $org AND at >= $since
GROUP BY kind, unit
