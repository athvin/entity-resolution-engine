import { FrontDoorEyebrow, FrontDoorHeadline } from "./front-door-frame";
import "./join.css";

/** How many of the workspace's records the stage draws. Placeholders: the
 * newcomer is not a member yet, so nothing of the workspace's real data is
 * shown — only that it is a living workspace with records in it. */
const RECORDS = 6;

/**
 * /join's scene (#1403): step into a living workspace. The workspace's name
 * over its records, and the newcomer waiting beside them with their role.
 * When the join is confirmed by the server (`joined`), the records shuffle
 * along to make a space at the front and the newcomer steps into it.
 *
 * The records are placeholder marks (bars, no text): the person has not
 * joined yet, so the stage shows that the workspace is alive, never what is
 * in it. Decorative (`aria-hidden`); the card says the same in words.
 */
export function JoinStage({
  workspace,
  role,
  initial,
  joined,
  moving,
}: {
  workspace: string;
  role: string;
  /** The newcomer's initial, for their mark. */
  initial: string;
  joined: boolean;
  /** Animate the shuffle (a pointer press, motion allowed); otherwise it just is. */
  moving: boolean;
}) {
  return (
    <>
      <FrontDoorEyebrow>A living workspace</FrontDoorEyebrow>
      <FrontDoorHeadline lines={["Your team is already here.", "It makes room for you."]} />
      <figure className="join-scene" data-testid="join-scene">
        <div className="join-ground" aria-hidden="true" data-joined={joined} data-moving={moving}>
          <p className="join-ground-name">{workspace}</p>
          <div className="join-records">
            <span className="join-newcomer" data-testid="join-newcomer">
              <span className="join-newcomer-mark">{initial}</span>
              <span className="join-newcomer-role">You · {role}</span>
            </span>
            {Array.from({ length: RECORDS }, (_, index) => (
              <span key={index} className="join-record" data-index={index}>
                <span className="join-record-bar" data-w="long" />
                <span className="join-record-bar" data-w="short" />
              </span>
            ))}
          </div>
        </div>
        <figcaption className="front-door-caption">
          <span>{workspace} already has records; it makes room for you.</span>
        </figcaption>
      </figure>
    </>
  );
}
