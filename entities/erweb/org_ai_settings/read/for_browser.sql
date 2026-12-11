SELECT org, enabled, model, encode(ciphertext, 'hex') AS ciphertext,
       encode(nonce, 'hex') AS nonce, key_set_at, updated_by, updated_at
FROM erweb.org_ai_settings
WHERE org = $org
