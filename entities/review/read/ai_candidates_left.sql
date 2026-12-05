SELECT count(*) AS n
FROM lake.main.review_queue AT (VERSION => $snapshot)
WHERE status = 'open' AND reason = 'gray_band'
  AND rec_a_key IS NOT NULL AND rec_b_key IS NOT NULL
  AND ($after_created_at IS NULL
       OR created_at > CAST($after_created_at AS TIMESTAMP)
       OR (created_at = CAST($after_created_at AS TIMESTAMP) AND id > $after_id))
