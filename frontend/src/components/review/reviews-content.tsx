"use client";

import { useState } from "react";

import { PageHeader } from "@/components/ui/page-header";
import { PillTabs } from "@/components/ui/pill-tabs";
import { effectiveRole, useSession } from "@/lib/query/hooks";
import { ROLE_RANK } from "@/lib/domain/roles";
import { AiDecisions } from "./ai-decisions";
import { AssertionLibrary } from "./assertion-library";
import { ReviewInbox } from "./review-inbox";

const TABS = [
  { id: "inbox", label: "Inbox" },
  { id: "ai", label: "Decided by AI" },
  { id: "assertions", label: "Assertions" },
] as const;

export function ReviewsContent({ org }: { org: string }) {
  const [tab, setTab] = useState<(typeof TABS)[number]["id"]>("inbox");
  const session = useSession();
  const role = effectiveRole(session.data, org);
  const isSteward = role !== null && ROLE_RANK[role] >= ROLE_RANK.steward;

  return (
    <div
      className="mx-auto flex h-full w-full max-w-6xl min-w-0 flex-col gap-4"
      data-testid="reviews-page"
    >
      <PageHeader
        title="Reviews"
        description="Pairs that scored between your two thresholds, so a person decides."
        tabs={
          <PillTabs
            tabs={TABS}
            value={tab}
            onChange={setTab}
            label="Review tabs"
            testId={(id) => `tab-${id}`}
          />
        }
      />
      {tab === "inbox" ? (
        <ReviewInbox org={org} isSteward={isSteward} />
      ) : tab === "ai" ? (
        <AiDecisions org={org} isSteward={isSteward} />
      ) : (
        <AssertionLibrary org={org} isSteward={isSteward} />
      )}
    </div>
  );
}
