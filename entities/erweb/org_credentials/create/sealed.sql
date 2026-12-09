INSERT INTO erweb.org_credentials (org, role, key_id, ciphertext, nonce)
VALUES ($org, CAST(CAST($role AS text) AS erweb.org_role), $key_id,
        decode($ciphertext, 'hex'), decode($nonce, 'hex'))
