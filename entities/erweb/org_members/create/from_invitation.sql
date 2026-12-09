INSERT INTO erweb.org_members (user_id, org, role, added_by)
SELECT $user_id, org, role, invited_by FROM erweb.invites WHERE id = $invite_id AND accepted_at IS NULL
ON CONFLICT (user_id, org) DO NOTHING
