SELECT id, org_id, dataset_id, job_id, run_id, review_id, rec_a_key, rec_b_key, match_probability, review_created_at, outcome, verdict, confidence, reasoning, abstention, model, input_tokens, output_tokens, resolution, action_id, decided_by, overridden_by, overridden_at, created_at, updated_at
FROM public.ai_adjudications
WHERE org_id = $org_id AND dataset_id = $dataset_id
  AND ($outcome::text IS NULL OR outcome = $outcome)
  AND ($review_ids::text IS NULL OR review_id = ANY(string_to_array($review_ids, chr(31))))
  AND ($before_id::text IS NULL OR id < $before_id)
ORDER BY id DESC
LIMIT $limit
