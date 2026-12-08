SELECT s.id AS session_id, s.user_id,
       u.is_super_admin AND (u.super_admin_source IS DISTINCT FROM 'google_domain' OR s.absolute_expiry) AS super_admin,
       CASE WHEN s.impersonation_expires_at > now() THEN s.impersonating_org END AS acting_org,
       CASE WHEN s.impersonation_expires_at > now() THEN CAST(s.impersonated_role AS text) END AS acting_role
FROM erweb.sessions AS s
JOIN erweb.users AS u ON u.id = s.user_id
WHERE s.token_hash = $token_hash AND s.expires_at > now() AND u.disabled_at IS NULL
FOR SHARE OF s, u
