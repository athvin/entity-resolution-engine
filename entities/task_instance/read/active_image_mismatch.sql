SELECT id, image_digest
FROM public.task_instances
WHERE live IS TRUE
  AND state NOT IN ('succeeded', 'skipped', 'failed', 'timed_out',
                    'upstream_failed', 'upstream_skipped', 'canceled')
  AND image_digest IS DISTINCT FROM $expected_image
LIMIT 1
