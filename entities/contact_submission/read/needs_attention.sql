SELECT COUNT(*) AS total
FROM public.contact_submissions
WHERE state IN ('failed', 'uncertain')
   OR (state IN ('pending', 'sending', 'submitted') AND created_at <= now() - INTERVAL '15 minutes')
