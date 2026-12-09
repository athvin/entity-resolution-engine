INSERT INTO erweb.org_members (user_id, org, role, added_by)
VALUES ($user, $org, 'admin', $email)
ON CONFLICT (user_id, org) DO NOTHING
