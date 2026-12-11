INSERT INTO erweb.org_ai_settings (org, enabled, model, ciphertext, nonce, key_set_at, updated_by)
VALUES ($org, $enabled, $model, decode($ciphertext, 'hex'), decode($nonce, 'hex'), $key_set_at, $updated_by)
ON CONFLICT (org) DO UPDATE
SET enabled = EXCLUDED.enabled, model = EXCLUDED.model, ciphertext = EXCLUDED.ciphertext,
    nonce = EXCLUDED.nonce, key_set_at = EXCLUDED.key_set_at, updated_by = EXCLUDED.updated_by,
    updated_at = now()
