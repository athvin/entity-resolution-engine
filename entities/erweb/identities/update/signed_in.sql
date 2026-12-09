UPDATE erweb.identities SET last_login_at = clock_timestamp() WHERE id = $id AND user_id = $user_id
