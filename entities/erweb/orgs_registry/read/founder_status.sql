SELECT provision_state
FROM erweb.orgs_registry
WHERE org = $org AND provisioned_by_user = $user AND founded_by_subject IS NOT NULL
