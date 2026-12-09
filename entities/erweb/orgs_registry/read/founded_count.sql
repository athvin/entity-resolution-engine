SELECT count(*) AS n FROM erweb.orgs_registry
WHERE founded_by_subject IS NOT NULL AND registered_at >= $day_start AND registered_at < $day_end
