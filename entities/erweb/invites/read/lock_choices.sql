SELECT id, org FROM erweb.invites
WHERE id IN (SELECT jsonb_array_elements_text(CAST($invite_ids AS jsonb)))
  AND email = $email AND accepted_at IS NULL AND expires_at > clock_timestamp()
  AND (CAST($link_hash AS text) IS NULL OR token_hash = $link_hash)
ORDER BY id FOR UPDATE
