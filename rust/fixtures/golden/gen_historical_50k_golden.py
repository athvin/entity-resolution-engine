"""Generate the historical_50k golden oracle with Splink (#1206).

The steps mirror rust/crates/dedupe-core/tests/golden_historical_50k.rs:
prior from two deterministic rules at recall 0.7, u by deterministic random
sampling at 1e6 pairs, EM on first_name then surname with term frequencies OFF,
predict, and cluster at 0.95.

Usage: python gen_historical_50k_golden.py <rust/ dir> <out dir> [--ascii]

--ascii folds every text column to ASCII in SQL (the same expression the Rust
test applies), which is the twin `historical_50k_ascii` uses. Verified on
2026-11-29: with Splink 5.0.0 on DuckDB 1.5.5 this script reproduces the
committed `historical_50k` golden exactly, and its `--ascii` output is matched
bit-for-bit by dedupe-core on DuckDB 2.0.1.
"""
import json, sys
from pathlib import Path
import duckdb, splink
from splink import Linker
from splink.internals.duckdb.database_api import DuckDBAPI

FOLD = "regexp_replace(strip_accents({c}), '[^\\x00-\\x7F]', '', 'g')"
root, out = Path(sys.argv[1]), Path(sys.argv[2])
ascii_ = "--ascii" in sys.argv
out.mkdir(parents=True, exist_ok=True)
con = duckdb.connect()
src = f"read_parquet('{root}/fixtures/datasets/historical_50k.parquet')"
if ascii_:
    cols = con.sql(f"describe select * from {src}").fetchall()
    text = [c for c, t, *_ in cols if t == "VARCHAR" and c not in ("unique_id", "cluster")]
    src = "(select * replace (" + ", ".join(FOLD.format(c=c) + f" as {c}" for c in text) + f") from {src})"
con.sql(f"create table h50k as select * from {src}")
linker = Linker(DuckDBAPI(connection=con).register("h50k"),
                json.loads((root / "fixtures/golden/historical_50k/model_initial.json").read_text()))
det = [
    '(l."first_name" = r."first_name") AND (l."surname" = r."surname") AND (l."dob" = r."dob")',
    '(l."postcode_fake" = r."postcode_fake") AND (l."dob" = r."dob")',
]
linker.training.estimate_probability_two_random_records_match(det, recall=0.7)
linker.training.estimate_u_using_random_sampling(max_pairs=1e6)
for rule in ['l."first_name" = r."first_name"', 'l."surname" = r."surname"']:
    linker.training.estimate_parameters_using_expectation_maximisation(
        rule, estimate_without_term_frequencies=True)
(out / "model_final.json").write_text(json.dumps(linker.misc.save_model_to_json(), indent=2))
preds = linker.inference.predict()
con.sql(f"copy (select * from {preds.physical_name}) to '{out}/predictions.parquet' (format parquet)")
clusters = linker.clustering.cluster_pairwise_predictions_at_threshold(preds, 0.95)
con.sql(f"copy (select * from {clusters.physical_name}) to '{out}/clusters.parquet' (format parquet)")
print("splink", splink.__version__, "duckdb", duckdb.__version__, "ascii" if ascii_ else "unfolded")
