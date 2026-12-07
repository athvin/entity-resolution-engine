INSERT INTO public.ai_adjudications
  (id, org_id, dataset_id, job_id, run_id, review_id, rec_a_key, rec_b_key, match_probability,
   review_created_at, outcome, verdict, confidence, reasoning, abstention, model,
   input_tokens, output_tokens, resolution, action_id, decided_by)
VALUES
  ($id, $org_id, $dataset_id, $job_id, $run_id, $review_id, $rec_a_key, $rec_b_key, $match_probability,
   $review_created_at, $outcome, $verdict, $confidence, $reasoning, $abstention, $model,
   $input_tokens, $output_tokens, $resolution, $action_id, $decided_by)
ON CONFLICT (dataset_id, review_id) DO NOTHING
RETURNING id, org_id, dataset_id, job_id, run_id, review_id, rec_a_key, rec_b_key, match_probability, review_created_at, outcome, verdict, confidence, reasoning, abstention, model, input_tokens, output_tokens, resolution, action_id, decided_by, overridden_by, overridden_at, created_at, updated_at
