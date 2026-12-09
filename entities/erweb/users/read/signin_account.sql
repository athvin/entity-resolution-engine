SELECT id, disabled_at IS NOT NULL AS disabled, password_hash IS NOT NULL AS has_password,
       is_super_admin, CAST(super_admin_source AS text) AS super_admin_source
FROM erweb.users WHERE id = $id FOR UPDATE
