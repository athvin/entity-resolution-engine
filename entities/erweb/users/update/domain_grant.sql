UPDATE erweb.users SET is_super_admin = $enabled,
       super_admin_source = CASE WHEN $enabled THEN 'google_domain'::erweb.super_admin_source END
WHERE id = $user_id
