WITH locked AS MATERIALIZED (
    SELECT s.id, s.user_id, u.email, u.display_name, u.password_hash IS NOT NULL AS has_password,
           CAST(u.super_admin_source AS text) AS super_admin_source,
           u.is_super_admin AND (u.super_admin_source IS DISTINCT FROM 'google_domain' OR s.absolute_expiry) AS super_admin,
           s.impersonating_org, CAST(s.impersonated_role AS text) AS impersonated_role,
           s.impersonation_expires_at, s.expires_at
    FROM erweb.sessions AS s
    JOIN erweb.users AS u ON u.id = s.user_id
    WHERE s.token_hash = $token_hash AND u.disabled_at IS NULL
    FOR SHARE OF s, u
)
SELECT id AS session_id, user_id, email, display_name, has_password, super_admin_source, super_admin,
       CASE WHEN impersonation_expires_at > clock_timestamp() THEN impersonating_org END AS acting_org,
       CASE WHEN impersonation_expires_at > clock_timestamp() THEN impersonated_role END AS acting_role,
       impersonation_expires_at AS acting_expires_at
FROM locked WHERE expires_at > clock_timestamp()
