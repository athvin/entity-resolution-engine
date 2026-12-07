UPDATE public.connections
SET last_checked_at = now(), last_check_ok = $ok, last_check_detail = $detail, updated_at = now()
WHERE org_id = $org_id AND id = $connection_id AND active
