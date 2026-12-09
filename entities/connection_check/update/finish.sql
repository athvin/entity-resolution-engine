UPDATE public.connection_checks
SET finished_at = now(), ok = $ok, detail = $detail, updated_at = now()
WHERE id = $check_id AND finished_at IS NULL
