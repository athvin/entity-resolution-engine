SELECT CASE WHEN b >= 100 THEN CAST(99 AS BIGINT) ELSE b END AS bucket,
       count(*) AS pairs
FROM (
  SELECT CASE WHEN CAST(x AS BIGINT) > x
              THEN CAST(x AS BIGINT) - 1
              ELSE CAST(x AS BIGINT)
         END AS b
  FROM (
    SELECT max(match_probability) * 100 + 0.000000001 AS x
    FROM lake.main.match_scores AT (VERSION => $snapshot)
    WHERE is_active
    GROUP BY rec_a_key, rec_b_key
  ) s
) t
GROUP BY CASE WHEN b >= 100 THEN CAST(99 AS BIGINT) ELSE b END
ORDER BY bucket
