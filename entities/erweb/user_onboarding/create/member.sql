INSERT INTO erweb.user_onboarding (user_id, org, tour_kind, tour_version)
VALUES ($user_id, $org, 'member', CAST(CAST($version AS bigint) AS integer))
ON CONFLICT (user_id, org, tour_kind) DO NOTHING
