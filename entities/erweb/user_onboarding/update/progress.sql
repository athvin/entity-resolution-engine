UPDATE erweb.user_onboarding
SET tour_version = CASE
        WHEN $offered AND tour_version < CAST($current_version AS bigint) THEN CAST(CAST($current_version AS bigint) AS integer)
        ELSE tour_version
    END,
    offered_at = CASE
        WHEN $offered AND (tour_version < CAST($current_version AS bigint) OR offered_at IS NULL) THEN $at
        ELSE offered_at
    END,
    started_at = CASE
        WHEN $offered AND tour_version < CAST($current_version AS bigint) THEN CASE WHEN $started THEN $at END
        WHEN $started AND started_at IS NULL THEN $at
        ELSE started_at
    END,
    completed_at = CASE
        WHEN $offered AND tour_version < CAST($current_version AS bigint) THEN CASE WHEN $completed THEN $at END
        WHEN $completed AND completed_at IS NULL THEN $at
        ELSE completed_at
    END,
    dismissed_at = CASE
        WHEN $offered AND tour_version < CAST($current_version AS bigint) THEN CASE WHEN $dismissed THEN $at END
        WHEN $dismissed AND dismissed_at IS NULL THEN $at
        ELSE dismissed_at
    END,
    last_step = CASE
        WHEN $offered AND tour_version < CAST($current_version AS bigint) THEN $last_step
        ELSE COALESCE($last_step, last_step)
    END
WHERE user_id = $user AND org = $org AND CAST(tour_kind AS text) = $kind
