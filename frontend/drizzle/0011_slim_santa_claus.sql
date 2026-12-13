ALTER TABLE "erweb"."orgs_registry" ADD COLUMN "founded_by_subject" text;--> statement-breakpoint
ALTER TABLE "erweb"."orgs_registry" ADD COLUMN "founded_entity_type" text;--> statement-breakpoint
ALTER TABLE "erweb"."orgs_registry" ADD COLUMN "provision_state" text;--> statement-breakpoint
CREATE UNIQUE INDEX "orgs_registry_founded_by_subject_idx" ON "erweb"."orgs_registry" USING btree ("founded_by_subject");