UPDATE public.orgs SET record_allowance = $record_allowance, plan = $plan, updated_at = now() WHERE name = $name
