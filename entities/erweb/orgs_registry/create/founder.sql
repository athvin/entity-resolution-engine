INSERT INTO erweb.orgs_registry (
  org, display_name, provisioned_by_user, founded_by_subject, founded_entity_type, provision_state,
  registered_at
)
VALUES ($org, $display_name, $user, $subject, $entity_type, 'provisioning', $registered_at)
ON CONFLICT DO NOTHING
