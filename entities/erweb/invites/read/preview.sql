SELECT i.org, i.email, CAST(i.role AS text) AS role,
       NOT EXISTS (SELECT 1 FROM erweb.users u WHERE u.email = i.email) AS needs_account
FROM erweb.invites i
WHERE i.token_hash = $token_hash AND i.accepted_at IS NULL AND i.expires_at > now()
