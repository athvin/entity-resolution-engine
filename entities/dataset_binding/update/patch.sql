UPDATE public.dataset_bindings
SET read_spec = $read_spec, cadence = $cadence, schedule_id = $schedule_id,
    result_kinds = $result_kinds, format = $format, delivery_trigger = $delivery_trigger,
    path_template = $path_template, updated_at = now()
WHERE dataset_id = $dataset_id AND id = $binding_id AND active
