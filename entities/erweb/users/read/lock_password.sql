SELECT id, password_hash, disabled_at IS NOT NULL AS disabled,
       is_super_admin AND super_admin_source IS DISTINCT FROM 'google_domain' AS super_admin
FROM erweb.users
WHERE id = $user_id
FOR UPDATE
