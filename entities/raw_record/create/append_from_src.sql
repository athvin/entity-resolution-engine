INSERT INTO lake.main.raw_records
  (id, source_system, source_record_id, payload, content_hash, is_deleted,
   deleted_at, ingest_batch_id, ingested_at, created_at, updated_at)
SELECT id, source_system, source_record_id, payload::json, content_hash, false,
       NULL::timestamp, ingest_batch_id, $ingested_at::timestamp,
       $ingested_at::timestamp, $ingested_at::timestamp
FROM __raw_src
WHERE seq >= $seq_from AND seq < $seq_to
ORDER BY seq
