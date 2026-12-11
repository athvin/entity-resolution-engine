INSERT INTO public.staged_steward_actions (id, org_id, dataset_id, action, created_by)
SELECT item ->> 'id', $org_id, $dataset_id, item -> 'action', $created_by
FROM jsonb_array_elements($actions) AS staged(item)
