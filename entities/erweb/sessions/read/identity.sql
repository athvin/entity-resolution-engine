SELECT s.id AS session_id, s.user_id, u.email, u.display_name,
       CAST(u.super_admin_source AS text) AS super_admin_source,
       u.is_super_admin AND (u.super_admin_source IS DISTINCT FROM 'google_domain' OR s.absolute_expiry) AS super_admin,
       CASE WHEN s.impersonation_expires_at > statement_timestamp() THEN s.impersonating_org END AS acting_org,
       CASE WHEN s.impersonation_expires_at > statement_timestamp() THEN CAST(s.impersonated_role AS text) END AS acting_role,
       s.impersonation_expires_at AS acting_expires_at
FROM erweb.sessions AS s
JOIN erweb.users AS u ON u.id = s.user_id
WHERE s.token_hash = $token_hash AND s.expires_at > clock_timestamp() AND u.disabled_at IS NULL
FOR SHARE OF s, u
