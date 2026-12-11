SELECT org, COUNT(*) AS credential_count
FROM erweb.org_credentials
GROUP BY org
