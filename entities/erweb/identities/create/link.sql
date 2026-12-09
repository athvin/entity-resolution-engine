INSERT INTO erweb.identities (id, user_id, provider, subject, email_at_link, hd_at_link, created_at, last_login_at)
VALUES ($id, $user_id, $provider, $subject, $email, $hd, clock_timestamp(), CASE WHEN $signed_in THEN clock_timestamp() END)
ON CONFLICT (provider, subject) DO NOTHING
