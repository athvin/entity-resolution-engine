INSERT INTO public.ai_usage_records
  (id, org_id, dataset_id, job_id, purpose, model, calls, abstentions, input_tokens, output_tokens)
VALUES
  ($id, $org_id, $dataset_id, $job_id, $purpose, $model, $calls, $abstentions, $input_tokens, $output_tokens)
ON CONFLICT (dataset_id, job_id, purpose, model) DO NOTHING
RETURNING id, org_id, dataset_id, job_id, purpose, model, calls, abstentions, input_tokens, output_tokens, created_at, updated_at
