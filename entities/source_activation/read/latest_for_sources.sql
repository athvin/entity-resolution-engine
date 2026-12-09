SELECT DISTINCT ON (a.source) a.source, a.id
FROM public.source_activations a
WHERE a.org_id = $org_id AND a.dataset_id = $dataset_id
ORDER BY a.source, a.created_at DESC, a.id DESC
