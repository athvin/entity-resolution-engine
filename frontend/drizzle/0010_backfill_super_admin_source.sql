-- Custom SQL migration file, put your code below! --
-- #1398: every super admin that exists before Google sign-in was granted by
-- hand, so it is `manual`. Only a `google_domain` grant is ever revoked
-- automatically (#1401), and a NULL source already reads as manual, so this is
-- the record being made explicit rather than a behaviour change. Idempotent:
-- it touches only super admins with no source yet.
UPDATE "erweb"."users" SET "super_admin_source" = 'manual' WHERE "is_super_admin" AND "super_admin_source" IS NULL;
