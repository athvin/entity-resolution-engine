SELECT id, provider, email_at_link, created_at, last_login_at
FROM erweb.identities WHERE user_id = $user_id
ORDER BY created_at, id
