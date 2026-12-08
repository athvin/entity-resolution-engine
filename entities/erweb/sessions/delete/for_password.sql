DELETE FROM erweb.sessions WHERE user_id = $user_id
  AND id IS DISTINCT FROM CAST($keep_session_id AS text)
