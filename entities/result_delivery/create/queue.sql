INSERT INTO public.result_deliveries AS d
  (id, org_id, dataset_id, dataset_binding_id, connection_id, run_id, kind, format, snapshot,
   config_version, delivery_trigger, job_id, object_key)
VALUES
  ($id, $org_id, $dataset_id, $dataset_binding_id, $connection_id, $run_id, $kind, $format,
   $snapshot, $config_version, $delivery_trigger, $job_id, $object_key)
ON CONFLICT (dataset_id, dataset_binding_id, run_id, kind) DO UPDATE
SET job_id = CASE WHEN d.state = 'sent' THEN d.job_id ELSE EXCLUDED.job_id END,
    connection_id = CASE WHEN d.state = 'sent' THEN d.connection_id ELSE EXCLUDED.connection_id END,
    format = CASE WHEN d.state = 'sent' THEN d.format ELSE EXCLUDED.format END,
    object_key = CASE WHEN d.state = 'sent' THEN d.object_key ELSE EXCLUDED.object_key END,
    state = CASE WHEN d.state = 'sent' THEN 'sent' ELSE 'queued' END,
    updated_at = now()
RETURNING id, org_id, dataset_id, dataset_binding_id, connection_id, run_id, kind, format, snapshot, config_version, delivery_trigger, state, attempts, job_id, object_key, manifest_key, rows, bytes, sha256, error_class, error_detail, sent_at, created_at, updated_at
