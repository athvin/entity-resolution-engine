SELECT CAST(tour_kind AS text) AS tour_kind, CAST(tour_version AS bigint) AS tour_version,
       offered_at, started_at, completed_at, dismissed_at, last_step
FROM erweb.user_onboarding
WHERE user_id = $user AND org = $org AND (CAST($kind AS text) IS NULL OR CAST(tour_kind AS text) = $kind)
ORDER BY tour_kind
LIMIT 1
