# `acct_16` — the second account corpus with declared truth

27 records across the same three sources as `acct_10` (`crm`, `vendors`,
`billing`, with the same column layouts), resolving to **16 accounts**, with ten
designed traps. It exists for #663: one corpus could not tell a corpus artefact
from a real account scale, and `acct_10` alone fitted 44 bits to 20 records.

`truth.csv` gives each row its account and `traps.csv` indexes each trap's rows.
Both are read only by tests; `persona_id` is stripped at delivery. The two
configs are `acct_10`'s, with only `tenant:` changed, so the same model is
measured on different data.

## The traps

| Trap | Rows | Pushes toward |
|---|---|---|
| `legal_suffix_variants` | c1, v1, b1 | a miss — "Northwind Traders Inc" / "NORTHWIND TRADERS" / "…, Incorporated" |
| `typo_domain` | c4, v4 | a miss — `fabrikram.com` for `fabrikam.com` |
| `acquisition_rename` | c5, b5 | a miss — "Wingtip Group" on Tailspin's domain, phone and postal |
| `dba_alias` | c13, b13 | a miss — "WGB Financial" for Woodgrove Bank |
| `missing_phone` | c11, b11 | a miss — one side of a true pair has no phone |
| `gray_band_pair` | c12, v12 | deliberately marginal — near-identical name, different domains, one phone missing |
| `shared_switchboard` | c6, v6, c7, v7 | a false merge — Adatum and Lucerne share a phone and a suite, two records each |
| `subsidiary_distinct` | c2, b2, c3 | a false merge — Contoso Pharmaceuticals at the parent's address |
| `same_name_distinct_company` | c8, v9 | a false merge — two unrelated "Pinnacle Group"s |
| `placeholder_domain` | c10, v10 | a false merge — two companies on `example.com` |

## What it measured

With the domain near-match config (`config_domain_jw.yaml`) and
`auto_merge: 0.99`, every scale from 30 to 48 bits resolves `acct_16` to its
truth except the gray-band pair, which stays apart at every scale (a reviewer's
call). From 52 bits, `shared_switchboard` fuses Adatum with Lucerne. With
`auto_merge: 0.95` it fuses from 44. Together with `acct_10`, which needs at
least 44, that bounds the account default to 44–48 (#663).

With term frequencies on `phone_e164` (a snapshot computed from the corpus),
the switchboard stays apart up to 100 bits, and together with `acct_10` the
window becomes 56–70 (#1360).
