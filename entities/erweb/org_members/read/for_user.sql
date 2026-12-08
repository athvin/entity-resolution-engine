SELECT org, CAST(role AS text) AS role
FROM erweb.org_members WHERE user_id = $user_id ORDER BY org
