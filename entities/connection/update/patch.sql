UPDATE public.connections
SET display_name = $display_name, directions = $directions, settings = $settings, updated_at = now()
WHERE org_id = $org_id AND id = $connection_id AND active
