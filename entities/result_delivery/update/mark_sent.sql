UPDATE public.result_deliveries
SET state = 'sent',
    attempts = attempts + 1,
    object_key = $object_key,
    manifest_key = $manifest_key,
    rows = $rows,
    bytes = $bytes,
    sha256 = $sha256,
    error_class = NULL,
    error_detail = NULL,
    sent_at = COALESCE(sent_at, now()),
    updated_at = now()
WHERE dataset_id = $dataset_id AND id = $delivery_id AND state <> 'sent'
