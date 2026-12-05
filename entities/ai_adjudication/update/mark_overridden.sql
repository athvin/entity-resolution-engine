UPDATE public.ai_adjudications
SET overridden_by = $overridden_by, overridden_at = now(), updated_at = now()
WHERE org_id = $org_id AND dataset_id = $dataset_id AND review_id = $review_id
  AND outcome = 'decided' AND overridden_at IS NULL
RETURNING id, org_id, dataset_id, job_id, run_id, review_id, rec_a_key, rec_b_key, match_probability, review_created_at, outcome, verdict, confidence, reasoning, abstention, model, input_tokens, output_tokens, resolution, action_id, decided_by, overridden_by, overridden_at, created_at, updated_at
