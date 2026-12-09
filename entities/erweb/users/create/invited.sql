INSERT INTO erweb.users (id, email, display_name, password_hash, is_super_admin)
VALUES ($id, $email, $display_name, $password_hash, FALSE)
ON CONFLICT (email) DO NOTHING
