import { DatasetGuard } from "@/components/shell/dataset-guard";
import { NewSourceWizard } from "@/components/sources/new-source-wizard";
import { SourcesContent } from "@/components/sources/sources-content";

export default function Sources({
  org,
  ds,
  newSource,
}: {
  org: string;
  ds: string;
  newSource: boolean;
}) {
  return (
    <DatasetGuard org={org} ds={ds}>
      {newSource ? (
        <NewSourceWizard key={`${org}/${ds}`} org={org} ds={ds} />
      ) : (
        <SourcesContent org={org} />
      )}
    </DatasetGuard>
  );
}
