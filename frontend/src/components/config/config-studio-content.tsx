import { ConfigStudio } from "./config-studio";
import { IgnoreWordsEditor } from "./ignore-words-editor";
import { LexiconEditor } from "./lexicon-editor";

export default function ConfigStudioContent({
  org,
  transformSource,
  transformAttribute,
}: {
  org: string;
  transformSource: string | undefined;
  transformAttribute: string | undefined;
}) {
  return (
    <div className="flex flex-col gap-4">
      <ConfigStudio
        org={org}
        transformSource={transformSource}
        transformAttribute={transformAttribute}
      />
      <LexiconEditor org={org} />
      <IgnoreWordsEditor org={org} />
    </div>
  );
}
