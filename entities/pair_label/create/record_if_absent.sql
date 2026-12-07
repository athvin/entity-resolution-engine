INSERT INTO public.pair_labels
  (id, org_id, dataset_id, rec_a_key, rec_b_key, verdict, origin, labeled_by,
   model_version, score_at_label, note)
VALUES
  ($label_id, $org_id, $dataset_id, $rec_a_key, $rec_b_key, $verdict, $origin, $labeled_by,
   $model_version, $score_at_label, $note)
ON CONFLICT (dataset_id, rec_a_key, rec_b_key) DO NOTHING
RETURNING id, org_id, dataset_id, rec_a_key, rec_b_key, verdict, origin, labeled_by,
          model_version, score_at_label, note, created_at, updated_at
