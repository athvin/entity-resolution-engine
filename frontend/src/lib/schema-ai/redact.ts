/**
 * A value's SHAPE: what may be said about a cell without saying the cell.
 *
 * **Sample files never leave the machine** at the wizard's mapping step, and
 * the cells they hold are real — a person's actual email, their actual phone
 * number. What an assistant may see instead is a shape: `aaa@aaa.aaa` rather
 * than `jane.doe@acme.com`. The shape is what distinguishes an email column
 * from a name column, which is the whole question being asked; the identity
 * of the person in row 1 is not.
 *
 * Used by the wizard's sample statistics (`src/lib/source-analysis/sample.ts`,
 * #1614), which er-server re-shapes with its own port of this function before
 * a model sees anything, and by the marketing mapping scene.
 */

/**
 * One value's SHAPE.
 *
 * Letters collapse to `a`, digits to `9`, and everything else survives as
 * itself — so structure (the `@`, the dots, the dashes) is preserved while
 * content is not. Runs are collapsed so `Jane` and `Jonathan` produce the same
 * shape rather than leaking a length that, combined with a rare surname, can
 * identify someone.
 *
 * This is deliberately lossy in one direction only: two different values can
 * share a shape, but a shape can never be read back to a value.
 */
export function shapeOf(value: string): string {
  let out = "";
  let last = "";
  for (const char of value.trim()) {
    // Any letter, not only ASCII: `é` passed through as itself would carry the
    // content this exists to drop. er-server's port treats letters the same.
    const token = /\p{L}/u.test(char) ? "a" : /[0-9]/.test(char) ? "9" : char;
    // Collapse runs of letters and digits; keep punctuation as written, since
    // `a@a.a` and `a@a.a.a` are genuinely different shapes.
    if (token === last && (token === "a" || token === "9")) continue;
    out += token;
    last = token;
  }
  return out.slice(0, 40);
}
