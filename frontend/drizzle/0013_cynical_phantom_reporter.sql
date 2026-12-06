CREATE TYPE "erweb"."tour_kind" AS ENUM('founder', 'member');--> statement-breakpoint
CREATE TABLE "erweb"."user_onboarding" (
	"user_id" text NOT NULL,
	"org" text NOT NULL,
	"tour_kind" "erweb"."tour_kind" NOT NULL,
	"tour_version" integer NOT NULL,
	"offered_at" timestamp with time zone,
	"started_at" timestamp with time zone,
	"completed_at" timestamp with time zone,
	"dismissed_at" timestamp with time zone,
	"last_step" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "user_onboarding_user_id_org_tour_kind_pk" PRIMARY KEY("user_id","org","tour_kind")
);
--> statement-breakpoint
ALTER TABLE "erweb"."user_onboarding" ADD CONSTRAINT "user_onboarding_user_id_users_id_fk" FOREIGN KEY ("user_id") REFERENCES "erweb"."users"("id") ON DELETE cascade ON UPDATE no action;