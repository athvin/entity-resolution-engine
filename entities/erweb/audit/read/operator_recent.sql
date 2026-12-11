SELECT id, at, user_id, acting_org, acting_role, impersonating, action, detail, trace_id, session_id
FROM erweb.audit
ORDER BY at DESC, id DESC
LIMIT 100
