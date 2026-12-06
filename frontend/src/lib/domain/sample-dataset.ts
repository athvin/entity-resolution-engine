/**
 * The founder tour's sample dataset (#1406, #1787): the name step 2 suggests
 * and the only name the BFF will create a SAMPLE dataset under.
 *
 * A sample dataset's records stay out of the org's record allowance, up to the
 * bundled sample's size (er-server's `SAMPLE_RECORDS`), so only the operator
 * token may flag one. The BFF holds that token, and it uses it for this one
 * name, only while the tours are on. A plain module, so the route handler and
 * the browser read one constant.
 */
export const SAMPLE_DATASET = "meridian-sample";
