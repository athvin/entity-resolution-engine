UPDATE erweb.invites SET accepted_at = clock_timestamp() WHERE id = $id AND accepted_at IS NULL
