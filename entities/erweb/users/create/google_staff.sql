INSERT INTO erweb.users (id, email, display_name, is_super_admin, super_admin_source)
VALUES ($id, $email, $display_name, TRUE, 'google_domain')
ON CONFLICT (email) DO NOTHING
