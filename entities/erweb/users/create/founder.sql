INSERT INTO erweb.users (id, email, display_name, terms_accepted_at, is_super_admin)
VALUES ($id, $email, $display_name, clock_timestamp(), FALSE)
ON CONFLICT (email) DO NOTHING
