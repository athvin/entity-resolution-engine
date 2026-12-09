UPDATE erweb.sessions
SET impersonating_org = $org,
    impersonated_role = CAST(CAST($role AS text) AS erweb.org_role),
    impersonation_expires_at = CASE WHEN CAST($org AS text) IS NULL THEN NULL
                                    ELSE clock_timestamp() + interval '1 hour' END
WHERE id = $session_id
