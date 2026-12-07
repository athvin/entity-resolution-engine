SELECT
  purpose,
  CAST(sum(calls) AS BIGINT) AS calls,
  CAST(sum(abstentions) AS BIGINT) AS abstentions,
  CAST(sum(input_tokens + output_tokens) AS BIGINT) AS tokens
FROM public.ai_usage_records
WHERE org_id = $org_id
  AND created_at >= CAST($since::text AS timestamptz)
GROUP BY purpose
ORDER BY purpose
