SELECT i.id, i.org, COALESCE(r.display_name, i.org) AS org_name,
       CAST(i.role AS text) AS role, COALESCE(u.display_name, i.invited_by) AS invited_by, i.expires_at
FROM erweb.invites i
LEFT JOIN erweb.orgs_registry r ON r.org = i.org
LEFT JOIN erweb.users u ON u.email = i.invited_by
WHERE i.email = $email AND i.accepted_at IS NULL AND i.expires_at > now()
  AND (CAST($link_hash AS text) IS NULL OR i.token_hash = $link_hash)
ORDER BY i.org, i.id
