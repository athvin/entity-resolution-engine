SELECT org, expires_at FROM erweb.invites WHERE email = $email AND accepted_at IS NULL ORDER BY org, id
