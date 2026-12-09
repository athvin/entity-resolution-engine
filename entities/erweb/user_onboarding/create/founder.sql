INSERT INTO erweb.user_onboarding (user_id, org, tour_kind, tour_version)
VALUES ($user, $org, 'founder', 1)
ON CONFLICT (user_id, org, tour_kind) DO NOTHING
