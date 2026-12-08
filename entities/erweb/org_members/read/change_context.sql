SELECT
    (SELECT CAST(role AS text) FROM erweb.org_members WHERE org = $org AND user_id = $actor) AS actor_role,
    (SELECT CAST(role AS text) FROM erweb.org_members WHERE org = $org AND user_id = $target) AS target_role,
    EXISTS (SELECT 1 FROM erweb.org_members WHERE org = $org AND role = 'admin' AND user_id <> $target) AS has_other_admin
