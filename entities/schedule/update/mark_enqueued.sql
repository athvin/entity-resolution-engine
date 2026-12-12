UPDATE public.schedules
SET last_enqueued_at = GREATEST(last_enqueued_at, $fired_at), updated_at = now()
WHERE id = $schedule_id
