SELECT id, password_hash, disabled_at IS NOT NULL AS disabled
FROM erweb.users WHERE email = $email
