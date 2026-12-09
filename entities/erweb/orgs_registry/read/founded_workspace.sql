SELECT org, provisioned_by_user
FROM erweb.orgs_registry WHERE founded_by_subject = $subject
