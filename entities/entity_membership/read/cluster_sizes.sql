SELECT size, count(*) AS entities
FROM (
  SELECT entity_id, count(*) AS size
  FROM lake.main.entity_membership AT (VERSION => $snapshot)
  GROUP BY entity_id
) g
GROUP BY size
ORDER BY size
