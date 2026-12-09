SELECT encode(ciphertext, 'hex') AS ciphertext, encode(nonce, 'hex') AS nonce
FROM erweb.org_ai_settings
WHERE org = $org
