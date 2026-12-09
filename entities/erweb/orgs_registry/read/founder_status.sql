SELECT display_name, provision_state, founded_entity_type
FROM erweb.orgs_registry
WHERE org = $org AND provisioned_by_user = $user AND founded_by_subject IS NOT NULL
