INSERT INTO public.dataset_bindings
  (id, org_id, dataset_id, connection_id, direction, source, read_spec, cadence, schedule_id,
   result_kinds, format, delivery_trigger, path_template)
VALUES
  ($binding_id, $org_id, $dataset_id, $connection_id, $direction, $source, $read_spec, $cadence,
   $schedule_id, $result_kinds, $format, $delivery_trigger, $path_template)
