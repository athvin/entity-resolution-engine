SELECT count(*) AS n,
       count(*) FILTER (WHERE phone_e164 IS NOT NULL AND phone_valid = false) AS junk,
       count(*) FILTER (WHERE COALESCE(updated_at_source, ingested_at)
                              < CAST(now() AS TIMESTAMP) - $stale_days * INTERVAL '1 day') AS stale
FROM lake.main.acct_int_std_records AT (VERSION => $snapshot)
