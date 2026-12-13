SELECT id, image_digest
FROM public.jobs
WHERE state IN ('dispatching', 'running', 'canceling')
  AND image_digest IS DISTINCT FROM $expected_image
LIMIT 1
