//! The lake-stage analyser catalog. The entity statements plan against the
//! entity-owned relations (the golden marts); the engine's *stage* SQL — the
//! mart-populating assembly in particular — also reads the intermediate lake
//! relations the pipeline builds: `int_std_records` (standardized records),
//! `entity_membership` and `entities`. Those are not entities, so they are modeled
//! here from the `er-schema` registry and added to the lake catalog, keyed by the
//! same store-qualified name, so stage SQL plans against one catalog.
//!
//! Coverage. Both the golden-record and the golden-*lineage* mart-assembly SQL
//! plan in full against this catalog. The record assembly needs the DuckDB
//! json/list function stubs in ff-analysis plus the stage rewrites for named
//! arguments and `::json` casts. The lineage assembly additionally builds DuckDB
//! `MAP { 'k': v }` literals and reads them with map-subscript field access
//! (`sources[source_system].priority_rank`): the literals and bare subscripts are
//! planned by ff-analysis's custom `ExprPlanner` (which keeps their inner column
//! references resolved), its `row_number()`/window stubs cover the ranking, and
//! the three-part `m[key].field` access — which DataFusion's dot-handling rejects
//! before the planner sees it — is folded to `element_at(m, key)` by
//! [`crate::rewrite_map_subscript`]. The test below plans both marts.

use std::sync::Arc;

use er_entity_spec::{Catalog, Store};
use ff_analysis::{FloatBitWidth, IntBitWidth};
use ff_analysis::{Nullability, RelSchema, SchemaCatalog, SqlType, TypedColumn};

/// The engine's entity-AGNOSTIC intermediate lake relations (not entity-owned)
/// that stage SQL reads — shared by the person and account pipelines alike. The
/// golden marts (`golden_records`, `golden_lineage` and the account variants)
/// are entities and already come from the catalog.
/// `int_std_records` is entity-specific (person vs account std payload) and is
/// modeled separately per entity type in [`build_lake_stage_catalog`].
const SHARED_STAGE_RELATIONS: [&str; 2] = ["entity_membership", "entities"];

/// Map an `er-schema` column type string (the eight-type vocabulary's spelling) to
/// the feather-flow `SqlType` subset.
fn schema_type_to_sql(type_str: &str) -> SqlType {
    match type_str {
        "BIGINT" => SqlType::Integer {
            bits: IntBitWidth::I64,
        },
        "DOUBLE" => SqlType::Float {
            bits: FloatBitWidth::F64,
        },
        "BOOLEAN" => SqlType::Boolean,
        "DATE" => SqlType::Date,
        "TIMESTAMP" => SqlType::Timestamp,
        "JSON" => SqlType::Json,
        "LIST(VARCHAR)" => SqlType::Array(Box::new(SqlType::String { max_length: None })),
        // VARCHAR and anything else land on String (the lake's default).
        _ => SqlType::String { max_length: None },
    }
}

/// A `RelSchema` from an `er-schema` column list (declaration order), attributed
/// to `table`.
fn rel_schema_from_columns(table: &str, columns: &[er_schema::model::Column]) -> RelSchema {
    let columns = columns
        .iter()
        .map(|c| TypedColumn {
            name: c.name.clone(),
            source_table: Some(table.to_string()),
            sql_type: schema_type_to_sql(&c.r#type),
            nullability: if c.nullable {
                Nullability::Nullable
            } else {
                Nullability::NotNull
            },
            provenance: vec![],
        })
        .collect();
    RelSchema::new(columns)
}

/// A `RelSchema` for a registry `TableSpec`: its columns in declaration order.
fn rel_schema(spec: &er_schema::model::TableSpec) -> RelSchema {
    rel_schema_from_columns(&spec.name, &spec.columns)
}

/// Build the lake-stage catalog: the DuckDB entity catalog (the golden marts) plus
/// the engine's intermediate lake relations, so a stage statement that joins marts
/// and intermediate tables plans against one `SchemaCatalog`. `account` selects the
/// account standardized payload for `int_std_records` (vs the person payload) — the
/// account mart-assembly SQL reads the same table name with account columns.
#[must_use]
pub fn build_lake_stage_catalog(entities: &Catalog, account: bool) -> SchemaCatalog {
    let mut catalog = crate::build_store_catalog(entities, Store::Duckdb);
    // `int_std_records` is entity-specific: person vs account standardized payload.
    catalog.insert(
        format!("{}.int_std_records", Store::Duckdb.qualifier()),
        Arc::new(rel_schema_from_columns(
            "int_std_records",
            &er_schema::model::int_std_record_columns(account),
        )),
    );
    // The shared, entity-agnostic intermediate tables come from the registry.
    for spec in er_schema::model::all_specs() {
        if SHARED_STAGE_RELATIONS.contains(&spec.name.as_str()) {
            catalog.insert(
                format!("{}.{}", Store::Duckdb.qualifier(), spec.name),
                Arc::new(rel_schema(&spec)),
            );
        }
    }
    catalog
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_analysis::sqlparser::dialect::DuckDbDialect;
    use ff_analysis::{FeatherFlowProvider, FunctionRegistry, UserFunctionStub};
    use std::path::PathBuf;

    fn entities_catalog() -> Catalog {
        let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../entities"));
        Catalog::load_dir(dir).expect("entities load")
    }

    const TEST_CONFIG: &str = include_str!("../../er-config/tests/fixtures/test.yaml");

    /// An account-vocabulary config: the person test config with its survivorship
    /// chains replaced by chains over the account attributes the account golden SQL
    /// resolves (`company_name`, `domain`, `phone_e164`, `address`). Only
    /// `phone_e164` carries a validity flag, so `validated` is used only there.
    fn acct_config() -> er_config::Config {
        let mut config = er_config::load_config_str(TEST_CONFIG).expect("config parses");
        config.survivorship = [
            (
                "company_name".to_string(),
                vec![
                    "source_priority".to_string(),
                    "frequency".to_string(),
                    "completeness".to_string(),
                ],
            ),
            (
                "domain".to_string(),
                vec!["source_priority".to_string(), "recency".to_string()],
            ),
            (
                "phone_e164".to_string(),
                vec![
                    "validated".to_string(),
                    "source_priority".to_string(),
                    "recency".to_string(),
                ],
            ),
            (
                "address".to_string(),
                vec!["recency".to_string(), "source_priority".to_string()],
            ),
        ]
        .into_iter()
        .collect();
        config
    }

    #[test]
    fn the_stage_catalog_carries_the_intermediate_relations() {
        let cat = build_lake_stage_catalog(&entities_catalog(), false);
        for rel in SHARED_STAGE_RELATIONS {
            assert!(
                cat.contains_key(&format!("lake.main.{rel}")),
                "stage catalog missing {rel}"
            );
        }
        // …plus the entity-specific int_std_records…
        assert!(cat.contains_key("lake.main.int_std_records"));
        // …alongside the entity-owned marts.
        assert!(cat.contains_key("lake.main.golden_records"));
        assert!(cat.contains_key("lake.main.golden_lineage"));
    }

    /// Plan a stage statement against the stage catalog, applying the stage
    /// rewrites (snapshot pin, DuckDB named args, ::json casts), returning its
    /// output column names. Panics with the SQL if it does not plan.
    fn plan_stage(catalog: &SchemaCatalog, sql: &str) -> Vec<String> {
        // The standardize-stage expression trees are deep enough to overflow a
        // test thread's default 2MB stack inside DataFusion's recursive
        // planner; a scoped 16MB thread gives planning the room it needs.
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn_scoped(scope, || {
                    // DuckDB's `error(varchar)` makes invalid record-key
                    // components fail during standardization. Feather-Flow's
                    // built-in function catalog does not model it yet; this
                    // plan-only stub preserves its varchar expression shape.
                    let error =
                        UserFunctionStub::new("error", vec!["VARCHAR".to_string()], "VARCHAR")
                            .expect("nonempty function name");
                    let registry = FunctionRegistry::with_user_functions(&[error], &[]);
                    let provider = FeatherFlowProvider::new(catalog, &registry);
                    let dialect = DuckDbDialect {};
                    let rewritten = crate::rewrite_lake(sql);
                    // The lambda rewrite matches the generator's literal output,
                    // so it runs before strip_named_args eats the `key := `s.
                    let planar = crate::rewrite_map_subscript(&crate::rewrite_json_casts(
                        &crate::strip_named_args(&crate::rewrite_dictionary_lambdas(
                            &crate::rewrite_metadata_lambdas(&rewritten.sql),
                        )),
                    ));
                    let plan =
                        crate::parse_and_plan(&planar, &dialect, &provider).unwrap_or_else(|e| {
                            panic!("stage SQL did not plan: {e}\n--- sql ---\n{sql}")
                        });
                    plan.schema()
                        .fields()
                        .iter()
                        .map(|f| f.name().clone())
                        .collect()
                })
                .expect("spawn planning thread")
                .join()
                .expect("planning thread")
        })
    }

    /// The stage catalog + the lexicon session temp (`seed_lexicon`'s fixed
    /// shape), for planning the standardization SQL that reads it.
    fn standardize_catalog(account: bool) -> SchemaCatalog {
        let mut catalog = build_lake_stage_catalog(&entities_catalog(), account);
        let lexicon: Vec<er_schema::model::Column> = [
            ("variant_a", "VARCHAR"),
            ("variant_b", "VARCHAR"),
            ("active", "BOOLEAN"),
        ]
        .iter()
        .map(|(name, ty)| er_schema::model::Column::new(*name, *ty, true).expect("lexicon column"))
        .collect();
        // The lexicon is a SESSION temp (seed_lexicon), not a lake relation —
        // the SQL references it by its bare name, so it is modeled under that
        // bare key (the declared-names gate rightly rejects a lake.main spelling).
        catalog.insert(
            "nickname_variants".to_string(),
            Arc::new(rel_schema_from_columns("nickname_variants", &lexicon)),
        );
        catalog
    }

    /// The standardization stage SQL — the config-driven stg union + the
    /// int_std supersession query, person and account — is a governed
    /// generator: its REAL output plans against raw_records (the entity
    /// catalog) + the modeled lexicon, through the analyser.
    #[test]
    fn the_standardize_stage_sql_plans_against_the_stage_catalog() {
        let config = er_config::load_config_str(TEST_CONFIG).expect("config parses");
        let catalog = standardize_catalog(false);

        let stg =
            er_standardize::stg_records_sql(&config, "lake.main.raw_records", "nickname_variants");
        let stg_cols = plan_stage(&catalog, &stg);
        for required in ["given_name", "name_variants", "metadata", "ingested_at"] {
            assert!(
                stg_cols.contains(&required.to_string()),
                "stg_records output missing {required}: {stg_cols:?}"
            );
        }

        let int_std = er_standardize::int_std_records_sql(
            &config,
            "lake.main.raw_records",
            "nickname_variants",
            "2000-01-01 00:00:00",
        );
        let int_cols = plan_stage(&catalog, &int_std);
        for required in [
            "id",
            "record_key",
            "std_version",
            "content_hash",
            "birth_date",
            "created_at",
            "updated_at",
        ] {
            assert!(
                int_cols.contains(&required.to_string()),
                "int_std_records output missing {required}: {int_cols:?}"
            );
        }

        // The staged rendering resolve standardizes its probe with (#1429)
        // plans to the same columns.
        let staged = er_standardize::int_std_records_sql_staged(
            &config,
            "lake.main.raw_records",
            "nickname_variants",
            "2000-01-01 00:00:00",
        );
        assert_eq!(plan_stage(&catalog, &staged), int_cols);
    }

    /// The account standardize fixture (account-shaped sources/column maps),
    /// shared with er-standardize's own tests.
    const ACCT_STD_CONFIG: &str =
        include_str!("../../er-standardize/tests/fixtures/acct_test.yaml");

    #[test]
    fn the_account_standardize_stage_sql_plans_against_the_account_catalog() {
        let config = er_config::load_config_str(ACCT_STD_CONFIG).expect("acct config parses");
        let catalog = standardize_catalog(true);

        let int_std = er_standardize::acct_int_std_records_sql(
            &config,
            "lake.main.raw_records",
            "2000-01-01 00:00:00",
        );
        let cols = plan_stage(&catalog, &int_std);
        let staged = er_standardize::acct_int_std_records_sql_staged(
            &config,
            "lake.main.raw_records",
            "2000-01-01 00:00:00",
        );
        assert_eq!(
            plan_stage(&catalog, &staged),
            cols,
            "the staged rendering (#1429)"
        );
        for required in [
            "id",
            "record_key",
            "company_name",
            "domain",
            "ingested_at",
            "created_at",
            "updated_at",
        ] {
            assert!(
                cols.contains(&required.to_string()),
                "acct_int_std_records output missing {required}: {cols:?}"
            );
        }
    }

    #[test]
    fn named_dictionary_modes_plan_in_person_and_account_standardization() {
        for (account, yaml) in [(false, TEST_CONFIG), (true, ACCT_STD_CONFIG)] {
            for mode in [
                er_config::DictionaryMode::Value,
                er_config::DictionaryMode::Words,
            ] {
                let mut config = er_config::load_config_str(yaml).unwrap();
                config.replacement_dictionaries.insert(
                    "street_types".into(),
                    [
                        ("Strasse".into(), "Street".into()),
                        ("O'Way".into(), "O'Road".into()),
                    ]
                    .into(),
                );
                config.transforms.insert(
                    if account {
                        "addr_street"
                    } else {
                        "address_line"
                    }
                    .into(),
                    vec![er_config::TransformRule::NamedDictionary {
                        dictionary: "street_types".into(),
                        mode,
                    }],
                );
                let sql = if account {
                    er_standardize::acct_int_std_records_sql(
                        &config,
                        "lake.main.raw_records",
                        "2000-01-01 00:00:00",
                    )
                } else {
                    er_standardize::int_std_records_sql(
                        &config,
                        "lake.main.raw_records",
                        "nickname_variants",
                        "2000-01-01 00:00:00",
                    )
                };
                assert!(
                    sql.contains("'Strasse'"),
                    "the selected attribute must actually render the rule"
                );
                let cols = plan_stage(&standardize_catalog(account), &sql);
                assert!(cols.contains(&"addr_street".to_string()));
            }
        }
    }

    /// The scoped master election (#993): every policy × protect plans against
    /// the entity catalog and yields one master per (entity, group).
    #[test]
    fn the_scoped_master_generator_plans_for_every_policy_and_topology() {
        let catalog = build_lake_stage_catalog(&entities_catalog(), false);
        let ranks: std::collections::BTreeMap<String, i64> =
            [("crm".to_string(), 1)].into_iter().collect();
        for policy in er_golden::MASTER_ELECTION_POLICIES {
            for protect in [false, true] {
                let sql = er_golden::scoped_masters_sql(policy, "lake.main", Some(&ranks), protect)
                    .expect("a vocabulary policy renders");
                let cols = plan_stage(&catalog, &sql);
                assert_eq!(
                    cols,
                    ["entity_id", "group_key", "master_key"],
                    "scoped masters ({policy}, protect={protect})"
                );
            }
        }
    }

    /// The Account twin of the scoped election (#1309): the same vectors over
    /// `acct_int_std_records` and `acct_golden_lineage`, and the SQL names
    /// neither person relation.
    #[test]
    fn the_account_scoped_master_generator_plans_for_every_policy_and_topology() {
        let catalog = build_lake_stage_catalog(&entities_catalog(), true);
        let ranks: std::collections::BTreeMap<String, i64> =
            [("crm".to_string(), 1)].into_iter().collect();
        for policy in er_golden::MASTER_ELECTION_POLICIES {
            for protect in [false, true] {
                let sql =
                    er_golden::acct_scoped_masters_sql(policy, "lake.main", Some(&ranks), protect)
                        .expect("a vocabulary policy renders");
                assert!(
                    !sql.contains("lake.main.int_std_records")
                        && !sql.contains("lake.main.golden_lineage"),
                    "the account election reads no person relation ({policy})"
                );
                let cols = plan_stage(&catalog, &sql);
                assert_eq!(
                    cols,
                    ["entity_id", "group_key", "master_key"],
                    "account scoped masters ({policy}, protect={protect})"
                );
            }
        }
    }

    /// The merge-plan generator (er-golden) is a governed generator like the
    /// mart assembly: every shape it can emit — the full policy vocabulary ×
    /// the protect-override topology × the since filter — plans against the
    /// entity catalog, with its bound `$1`/`$2` placeholders and window
    /// election intact. 2 entity types × 5 policies × 2 protect settings × 2 since settings = 40 vectors.
    #[test]
    fn the_merge_plan_generator_plans_for_every_policy_and_topology() {
        let ranks: std::collections::BTreeMap<String, i64> =
            [("crm".to_string(), 1), ("vendors".to_string(), 2)]
                .into_iter()
                .collect();
        for entity_type in [
            er_config::EntityType::Person,
            er_config::EntityType::Account,
        ] {
            let catalog = build_lake_stage_catalog(
                &entities_catalog(),
                entity_type == er_config::EntityType::Account,
            );
            for policy in er_golden::MASTER_ELECTION_POLICIES {
                for protect in [false, true] {
                    for since in [false, true] {
                        let sql = er_golden::merge_plans_sql(
                            policy,
                            "lake.main",
                            Some(&ranks),
                            protect,
                            since,
                            entity_type,
                        )
                        .expect("a vocabulary policy renders");
                        let cols = plan_stage(&catalog, &sql);
                        for required in [
                            "entity_id",
                            "master_key",
                            "member_count",
                            "record_key",
                            "phone_e164",
                            "company_name",
                            "domain",
                        ] {
                            assert!(
                                cols.contains(&required.to_string()),
                                "merge-plan ({entity_type:?}, {policy}, protect={protect}, since={since}) output \
                                 missing {required}: {cols:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_golden_record_mart_assembly_sql_plans_against_the_stage_catalog() {
        // The REAL golden_records mart-populating SQL, generated from a
        // representative config, planned against the stage catalog (marts +
        // intermediate tables) through the analyser — proving the DuckDB json/list
        // function stubs resolve and the statement is well-formed against the
        // schema. This is the design's "mart-populating statements under the analyser".
        let config = er_config::load_config_str(TEST_CONFIG).expect("config parses");
        let catalog = build_lake_stage_catalog(&entities_catalog(), false);

        let records = er_golden::golden_records_sql(
            &config,
            "lake.main.golden_lineage",
            "lake.main.int_std_records",
            "lake.main.entity_membership",
            "lake.main.entities",
            "2000-01-01 00:00:00",
        );
        let record_cols = plan_stage(&catalog, &records);
        for required in [
            "id",
            "metadata",
            "survivorship_version",
            "assembled_at",
            "created_at",
            "updated_at",
        ] {
            assert!(
                record_cols.contains(&required.to_string()),
                "golden_records output missing {required}: {record_cols:?}"
            );
        }

        // The lineage mart builds DuckDB MAP {} literals + map-subscript field
        // access; the ExprPlanner plans those (keeping the inner column refs
        // resolved), so it too plans against the stage catalog.
        let lineage = er_golden::golden_lineage_sql(
            &config,
            "lake.main.int_std_records",
            "lake.main.entity_membership",
            "lake.main.entities",
            "2000-01-01 00:00:00",
        )
        .expect("lineage sql renders");
        let lineage_cols = plan_stage(&catalog, &lineage);
        for required in [
            "id",
            "entity_id",
            "attribute",
            "record_key",
            "rule",
            "created_at",
            "updated_at",
        ] {
            assert!(
                lineage_cols.contains(&required.to_string()),
                "golden_lineage output missing {required}: {lineage_cols:?}"
            );
        }
    }

    #[test]
    fn the_account_mart_assembly_sql_plans_against_the_account_stage_catalog() {
        // The ACCOUNT mart-populating SQL, planned against an account stage catalog
        // (int_std_records modeled with the account standardized payload). Reuses the
        // same machinery the person marts proved — DuckDB json/list stubs, the
        // MAP-literal ExprPlanner, window stubs, and the element_at subscript rewrite
        // — against account columns, so both entity types are under the analyser.
        let config = acct_config();
        let catalog = build_lake_stage_catalog(&entities_catalog(), true);

        let records = er_golden::acct_golden_records_sql(
            &config,
            "lake.main.acct_golden_lineage",
            "lake.main.int_std_records",
            "lake.main.entity_membership",
            "lake.main.entities",
            "2000-01-01 00:00:00",
        );
        let record_cols = plan_stage(&catalog, &records);
        for required in [
            "id",
            "metadata",
            "survivorship_version",
            "assembled_at",
            "created_at",
            "updated_at",
        ] {
            assert!(
                record_cols.contains(&required.to_string()),
                "acct_golden_records output missing {required}: {record_cols:?}"
            );
        }

        let lineage = er_golden::acct_golden_lineage_sql(
            &config,
            "lake.main.int_std_records",
            "lake.main.entity_membership",
            "lake.main.entities",
            "2000-01-01 00:00:00",
        )
        .expect("account lineage sql renders");
        let lineage_cols = plan_stage(&catalog, &lineage);
        for required in [
            "id",
            "entity_id",
            "attribute",
            "record_key",
            "rule",
            "created_at",
            "updated_at",
        ] {
            assert!(
                lineage_cols.contains(&required.to_string()),
                "acct_golden_lineage output missing {required}: {lineage_cols:?}"
            );
        }
    }

    #[test]
    fn valid_person_and_account_group_tokens_plan_in_lineage_sql() {
        for (account, fields, token) in [
            (false, ["given_name", "family_name"], "full_name"),
            (true, ["company_name", "domain"], "company_domain"),
        ] {
            let mut config = if account {
                acct_config()
            } else {
                er_config::load_config_str(TEST_CONFIG).unwrap()
            };
            for field in fields {
                config.survivorship.remove(field);
            }
            config.survivorship.insert(
                token.to_string(),
                vec!["recency".to_string(), "record_key ASC".to_string()],
            );
            config.survivorship_groups.insert(
                token.to_string(),
                er_config::SurvivorshipGroup {
                    fields: fields.map(str::to_string).to_vec(),
                    controlling: None,
                },
            );
            let sql = if account {
                er_golden::acct_golden_lineage_sql(
                    &config,
                    "lake.main.int_std_records",
                    "lake.main.entity_membership",
                    "lake.main.entities",
                    "2000-01-01 00:00:00",
                )
            } else {
                er_golden::golden_lineage_sql(
                    &config,
                    "lake.main.int_std_records",
                    "lake.main.entity_membership",
                    "lake.main.entities",
                    "2000-01-01 00:00:00",
                )
            }
            .unwrap();
            assert!(sql.contains(&format!("attr_{token}")));
            let catalog = build_lake_stage_catalog(&entities_catalog(), account);
            let columns = plan_stage(&catalog, &sql);
            assert!(columns.contains(&"attribute".to_string()));
        }
    }
}
