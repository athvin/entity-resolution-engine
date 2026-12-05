INSERT INTO public.connections
  (id, org_id, name, display_name, provider, directions, settings, salesforce_connection_id, secret_ref)
VALUES
  ($connection_id, $org_id, $name, $display_name, $provider, $directions, $settings, $salesforce_connection_id, $secret_ref)
