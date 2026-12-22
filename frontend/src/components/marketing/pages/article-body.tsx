import Link from "next/link";
import type { ReactNode } from "react";

import { Bullets, Section } from "./page-kit";
import type { ArticleSection } from "./resources-content";

/**
 * A line of article copy with its links: `[label](/path)` or
 * `[label](https://…)`. That is the whole markup, so content files stay plain
 * strings that tests can read and link-check.
 */
export function RichText({ text }: { text: string }) {
  const out: ReactNode[] = [];
  let end = 0;
  for (const match of text.matchAll(/\[([^\]]+)\]\(([^)\s]+)\)/g)) {
    const [whole, label, href] = match;
    if (!label || !href) continue;
    out.push(text.slice(end, match.index));
    out.push(
      href.startsWith("/") ? (
        <Link key={match.index} href={href} className="article-link">
          {label}
        </Link>
      ) : (
        <a key={match.index} href={href} className="article-link">
          {label}
        </a>
      ),
    );
    end = match.index + whole.length;
  }
  out.push(text.slice(end));
  return <>{out}</>;
}

function Prose({ paragraphs }: { paragraphs: readonly string[] }) {
  return paragraphs.map((p) => (
    <p key={p}>
      <RichText text={p} />
    </p>
  ));
}

function Points({ points }: { points: readonly string[] }) {
  return (
    <Bullets
      items={points.map((p) => (
        <RichText key={p} text={p} />
      ))}
    />
  );
}

/** The sections of a guide, a post or a long solution page: H2s, with H3s under them. */
export function ArticleBody({ sections }: { sections: readonly ArticleSection[] }) {
  return sections.map((part) => (
    <Section key={part.heading} title={part.heading} intro={<Prose paragraphs={part.paragraphs} />}>
      {part.points && <Points points={part.points} />}
      {part.table && (
        <div className="page-example article-table">
          <p className="article-table-title">{part.table.caption}</p>
          <div
            className="page-example-scroll"
            tabIndex={0}
            role="region"
            aria-label={part.table.caption}
          >
            <table aria-label={part.table.caption}>
              <thead>
                <tr>
                  {part.table.columns.map((c) => (
                    <th key={c} scope="col">
                      {c}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {part.table.rows.map(([head, ...cells]) => (
                  <tr key={head}>
                    <th scope="row">{head}</th>
                    {cells.map((cell, i) => (
                      <td key={part.table?.columns[i + 1]}>
                        <RichText text={cell} />
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
      {part.subsections?.map((sub) => (
        <div key={sub.heading} className="article-subsection">
          <h3>{sub.heading}</h3>
          <div className="page-section-intro story-muted">
            <Prose paragraphs={sub.paragraphs} />
          </div>
          {sub.points && <Points points={sub.points} />}
        </div>
      ))}
    </Section>
  ));
}
