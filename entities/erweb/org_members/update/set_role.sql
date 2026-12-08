UPDATE erweb.org_members SET role = CAST(CAST($role AS text) AS erweb.org_role)
WHERE org = $org AND user_id = $user_id
