import { GoldenCard } from "./marks";
import { MERIDIAN_ENTITY, MERIDIAN_NAME } from "./meridian";
import { ScenePlayback } from "./scene-playback";
import "./scene.css";
import "./isolation-figure.css";

/** What each organisation holds for itself (tests/verified-features.ts, VERIFIED rows only). */
const STORES = ["Its own database", "Its own storage area", "Encrypted at rest"] as const;

/**
 * /security's figure: Meridian Supply's golden record sits inside its own
 * organisation's database and storage, and another organisation that asks for
 * the same record is answered as if it did not exist. Both halves are what the
 * page says in words ("Your data is kept apart"), and both are VERIFIED in the
 * feature inventory: a separate database and storage area per customer, and a
 * cross-organisation read refused as not found.
 *
 * It sits right under the intro, in the first screen, so it plays itself once
 * when first seen (ScenePlayback, with Replay); its normal styles are the
 * finished picture, which reduced motion and the baselines see.
 */
export function IsolationFigure() {
  const stage = "security-isolation-stage";
  return (
    <figure className="isolate" data-testid="isolation-figure">
      <div className="isolate-stage" id={stage} aria-hidden="true">
        <div className="isolate-org" data-index={0}>
          <p className="isolate-org-name">Your organisation</p>
          <ul className="isolate-stores">
            {STORES.map((store) => (
              <li key={store}>{store}</li>
            ))}
          </ul>
          <GoldenCard
            className="isolate-golden"
            entity={MERIDIAN_ENTITY}
            title={MERIDIAN_NAME}
            fields={[{ field: "Read by", value: "your members, by role" }]}
          />
        </div>
        <span className="isolate-wall" />
        <div className="isolate-org isolate-other" data-index={1}>
          <p className="isolate-org-name">Another organisation</p>
          <ul className="isolate-stores">
            {STORES.map((store) => (
              <li key={store}>{store}</li>
            ))}
          </ul>
          <div className="isolate-request">
            <span className="isolate-ask">Asks for {MERIDIAN_ENTITY}</span>
            <strong className="isolate-answer">Not found</strong>
          </div>
        </div>
      </div>
      <figcaption className="isolate-caption">
        <span>
          Your records live in your organisation&apos;s own database and storage area. Another
          organisation asking for one of them is answered as if it did not exist.
        </span>
        <ScenePlayback target={stage} label="Replay the records kept apart" />
      </figcaption>
    </figure>
  );
}
