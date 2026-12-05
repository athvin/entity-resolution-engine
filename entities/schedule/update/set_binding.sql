UPDATE public.schedules
SET cron = $cron, params = $params, updated_at = now()
WHERE dataset_id = $dataset_id AND id = $schedule_id AND source = 'binding'
