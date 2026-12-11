INSERT INTO erweb.orgs_registry (org, display_name, provisioned_by_user, provision_job_id)
VALUES ($org, $display_name, $user, $job)
ON CONFLICT (org) DO UPDATE SET provision_job_id = EXCLUDED.provision_job_id
WHERE EXCLUDED.provision_job_id IS NOT NULL
  AND orgs_registry.provision_job_id IS DISTINCT FROM EXCLUDED.provision_job_id
