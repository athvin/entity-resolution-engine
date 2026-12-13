-- er-contract: historical identity index shipped before concurrent builds were required on existing tables; retain the applied migration and use CONCURRENTLY for every new index on an existing table.
ALTER TABLE "erweb"."orgs_registry" ADD COLUMN "founded_by_subject" text;--> statement-breakpoint
ALTER TABLE "erweb"."orgs_registry" ADD COLUMN "founded_entity_type" text;--> statement-breakpoint
ALTER TABLE "erweb"."orgs_registry" ADD COLUMN "provision_state" text;--> statement-breakpoint
CREATE UNIQUE INDEX "orgs_registry_founded_by_subject_idx" ON "erweb"."orgs_registry" USING btree ("founded_by_subject");