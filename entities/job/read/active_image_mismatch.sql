SELECT id, image_digest
FROM public.jobs
WHERE state NOT IN ('succeeded', 'failed', 'canceled')
  AND image_digest IS DISTINCT FROM $expected_image
LIMIT 1
