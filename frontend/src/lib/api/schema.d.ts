export interface paths {
    "/healthz": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** liveness */
        get: operations["get_healthz"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/merge/confirm": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** confirm an entity merge preview */
        post: operations["post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_merge_confirm"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/merge/preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** preview an entity merge */
        post: operations["post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_merge_preview"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/split/confirm": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** confirm an entity split preview */
        post: operations["post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_split_confirm"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/internal/web/orgs/{org}/datasets/{ds}/entities/{entity_id}/split/preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** preview an entity split */
        post: operations["post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_split_preview"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/readyz": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** readiness */
        get: operations["get_readyz"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/audit": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the cross-tenant audit feed */
        get: operations["get_audit"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/email": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** send one transactional email */
        post: operations["post_email"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/internal/attempts/{attempt_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The work order for one claimed attempt */
        get: operations["get_internal_attempts_by_attempt_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/internal/attempts/{attempt_id}/finish": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** The pod's terminal report */
        post: operations["post_internal_attempts_by_attempt_id_finish"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/internal/attempts/{attempt_id}/heartbeat": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** The 30 s liveness report */
        post: operations["post_internal_attempts_by_attempt_id_heartbeat"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/internal/attempts/{attempt_id}/remote": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** One write-ahead step of a remote execution attempt */
        post: operations["post_internal_attempts_by_attempt_id_remote"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/internal/attempts/{attempt_id}/start": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** The pod's first report */
        post: operations["post_internal_attempts_by_attempt_id_start"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/jobs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the cross-org queue view */
        get: operations["get_jobs"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list all orgs */
        get: operations["get_orgs"];
        put?: never;
        /** create an org */
        post: operations["post_orgs"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** an org's detail */
        get: operations["get_orgs_by_org"];
        put?: never;
        post?: never;
        /** purge an org */
        delete: operations["delete_orgs_by_org"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/ai-settings": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the org's AI switch */
        get: operations["get_orgs_by_org_ai_settings"];
        /** set the org's AI switch */
        put: operations["put_orgs_by_org_ai_settings"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/ai-usage": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the org's model calls er-server made, summed per purpose over the last `days` */
        get: operations["get_orgs_by_org_ai_usage"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/allowance": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        /** set or clear an org's record allowance, or put it on the free plan */
        patch: operations["patch_orgs_by_org_allowance"];
        trace?: never;
    };
    "/v1/orgs/{org}/api-keys": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list the org's API keys */
        get: operations["get_orgs_by_org_api_keys"];
        put?: never;
        /** mint an API key for the org, returning the plaintext ONCE */
        post: operations["post_orgs_by_org_api_keys"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/api-keys/{key_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** revoke an API key, org-scoped and idempotent */
        delete: operations["delete_orgs_by_org_api_keys_by_key_id"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/audit": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** an org's audit feed */
        get: operations["get_orgs_by_org_audit"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/connections": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list an org's active connections, every provider */
        get: operations["get_orgs_by_org_connections"];
        put?: never;
        /** register a connection */
        post: operations["post_orgs_by_org_connections"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/connections/aws-principal": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the AWS principal an S3 connection's role must trust */
        get: operations["get_orgs_by_org_connections_aws_principal"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/connections/{connection_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one connection */
        get: operations["get_orgs_by_org_connections_by_connection_id"];
        put?: never;
        post?: never;
        /** retire a connection */
        delete: operations["delete_orgs_by_org_connections_by_connection_id"];
        options?: never;
        head?: never;
        /** change a connection's label, directions or — for S3 — settings */
        patch: operations["patch_orgs_by_org_connections_by_connection_id"];
        trace?: never;
    };
    "/v1/orgs/{org}/connections/{connection_id}/test": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** test a connection */
        post: operations["post_orgs_by_org_connections_by_connection_id_test"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/connections/{connection_id}/writeback-authorization": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a connection's delegated writeback authorization, without tokens */
        get: operations["get_orgs_by_org_connections_by_connection_id_writeback_authorization"];
        put?: never;
        /** start delegating Salesforce writeback to a reviewing user */
        post: operations["post_orgs_by_org_connections_by_connection_id_writeback_authorization"];
        /** revoke a connection's delegated writeback authorization */
        delete: operations["delete_orgs_by_org_connections_by_connection_id_writeback_authorization"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/connections/{connection_id}/writeback-authorization/complete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** finish a delegated authorization */
        post: operations["post_orgs_by_org_connections_by_connection_id_writeback_authorization_complete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** an org's datasets */
        get: operations["get_orgs_by_org_datasets"];
        put?: never;
        /** create a dataset */
        post: operations["post_orgs_by_org_datasets"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one dataset's detail */
        get: operations["get_orgs_by_org_datasets_by_ds"];
        put?: never;
        post?: never;
        /** delete a dataset */
        delete: operations["delete_orgs_by_org_datasets_by_ds"];
        options?: never;
        head?: never;
        /** update a dataset's display fields */
        patch: operations["patch_orgs_by_org_datasets_by_ds"];
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/ai-adjudications": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** what the model said about this dataset's grey band */
        get: operations["get_orgs_by_org_datasets_by_ds_ai_adjudications"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/ai-review": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** judge the dataset's grey band now */
        post: operations["post_orgs_by_org_datasets_by_ds_ai_review"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/assertions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the assertion ledger */
        get: operations["get_orgs_by_org_datasets_by_ds_assertions"];
        put?: never;
        /** stage an always/never assertion on a pair */
        post: operations["post_orgs_by_org_datasets_by_ds_assertions"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/assertions/contradictions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the unsatisfiable rule sets */
        get: operations["get_orgs_by_org_datasets_by_ds_assertions_contradictions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/assertions/{assertion_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** stage an assertion retraction */
        delete: operations["delete_orgs_by_org_datasets_by_ds_assertions_by_assertion_id"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/bindings": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a dataset's bindings */
        get: operations["get_orgs_by_org_datasets_by_ds_bindings"];
        put?: never;
        /** attach a connection to a dataset */
        post: operations["post_orgs_by_org_datasets_by_ds_bindings"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one binding */
        get: operations["get_orgs_by_org_datasets_by_ds_bindings_by_binding_id"];
        put?: never;
        post?: never;
        /** remove a binding */
        delete: operations["delete_orgs_by_org_datasets_by_ds_bindings_by_binding_id"];
        options?: never;
        head?: never;
        /** change a binding's read spec, cadence or delivery settings */
        patch: operations["patch_orgs_by_org_datasets_by_ds_bindings_by_binding_id"];
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/bindings/{binding_id}/deliveries": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a destination's delivery journal, newest first */
        get: operations["get_orgs_by_org_datasets_by_ds_bindings_by_binding_id_deliveries"];
        put?: never;
        /** deliver a run to a destination now, or retry what failed */
        post: operations["post_orgs_by_org_datasets_by_ds_bindings_by_binding_id_deliveries"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/blocking-estimate": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** what a run would cost before it runs */
        get: operations["get_orgs_by_org_datasets_by_ds_blocking_estimate"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the org's active (published) config */
        get: operations["get_orgs_by_org_datasets_by_ds_config"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/draft": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** draft a config change from a sentence */
        post: operations["post_orgs_by_org_datasets_by_ds_config_draft"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/explain": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** explain one config rule in plain language */
        post: operations["post_orgs_by_org_datasets_by_ds_config_explain"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/starter": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** propose a starting matching config for the dataset's mapped attributes */
        post: operations["post_orgs_by_org_datasets_by_ds_config_starter"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/validate": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** validate a candidate config against a dataset without storing it */
        post: operations["post_orgs_by_org_datasets_by_ds_config_validate"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/versions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list an org's config versions, newest first */
        get: operations["get_orgs_by_org_datasets_by_ds_config_versions"];
        put?: never;
        /** create a draft config version */
        post: operations["post_orgs_by_org_datasets_by_ds_config_versions"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/versions/{version}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one config version with its `yaml` */
        get: operations["get_orgs_by_org_datasets_by_ds_config_versions_by_version"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/config/versions/{version}/publish": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** publish a draft config version */
        post: operations["post_orgs_by_org_datasets_by_ds_config_versions_by_version_publish"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/data-quality": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** data-quality scores over the org's lake */
        get: operations["get_orgs_by_org_datasets_by_ds_data_quality"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/distributions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the shape of the resolved corpus */
        get: operations["get_orgs_by_org_datasets_by_ds_distributions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/duplicates": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** duplicate groups (entities with >=2 members) */
        get: operations["get_orgs_by_org_datasets_by_ds_duplicates"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/entities/{entity_id}/links": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** every link touching one entity, from either side */
        get: operations["get_orgs_by_org_datasets_by_ds_entities_by_entity_id_links"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/entity-links": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** link two entities WITHOUT merging them */
        post: operations["post_orgs_by_org_datasets_by_ds_entity_links"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/entity-links/{link_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** remove a link */
        delete: operations["delete_orgs_by_org_datasets_by_ds_entity_links_by_link_id"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/exports": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** export the dataset's golden records or duplicate groups at one pinned snapshot, as one CSV or JSON Lines artifact */
        post: operations["post_orgs_by_org_datasets_by_ds_exports"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/exports/{export_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one export's state, row count and expiry */
        get: operations["get_orgs_by_org_datasets_by_ds_exports_by_export_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/exports/{export_id}/download": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** download a finished export's artifact */
        get: operations["get_orgs_by_org_datasets_by_ds_exports_by_export_id_download"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/extract": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** pull an sObject from Salesforce into this dataset */
        post: operations["post_orgs_by_org_datasets_by_ds_extract"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/golden-records": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a keyset page of the org's golden (resolved) records */
        get: operations["get_orgs_by_org_datasets_by_ds_golden_records"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one resolved entity with members/lineage/events */
        get: operations["get_orgs_by_org_datasets_by_ds_golden_records_by_entity_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/enrich": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** propose fills and normalizations for one golden record */
        post: operations["post_orgs_by_org_datasets_by_ds_golden_records_by_entity_id_enrich"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}/unmerge": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** split members out of a resolved entity */
        post: operations["post_orgs_by_org_datasets_by_ds_golden_records_by_entity_id_unmerge"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/ignore-words": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the org's ignore-words dictionary */
        get: operations["get_orgs_by_org_datasets_by_ds_ignore_words"];
        /** replace the org's ignore-words dictionary */
        put: operations["put_orgs_by_org_datasets_by_ds_ignore_words"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/imports": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** ingest-batch receipts */
        get: operations["get_orgs_by_org_datasets_by_ds_imports"];
        put?: never;
        /** upload one source's delivery */
        post: operations["post_orgs_by_org_datasets_by_ds_imports"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/imports/recent": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the most recent ingest-batch receipts */
        get: operations["get_orgs_by_org_datasets_by_ds_imports_recent"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/insights": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the resolution metrics over time */
        get: operations["get_orgs_by_org_datasets_by_ds_insights"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/insights/sources": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one run's per-source duplicate attribution */
        get: operations["get_orgs_by_org_datasets_by_ds_insights_sources"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/jobs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list an org's jobs, newest first */
        get: operations["get_orgs_by_org_datasets_by_ds_jobs"];
        put?: never;
        /** enqueue a job for an org */
        post: operations["post_orgs_by_org_datasets_by_ds_jobs"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one job by id */
        get: operations["get_orgs_by_org_datasets_by_ds_jobs_by_job_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/cancel": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** cancel a job */
        post: operations["post_orgs_by_org_datasets_by_ds_jobs_by_job_id_cancel"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** requeue a failed/canceled job */
        post: operations["post_orgs_by_org_datasets_by_ds_jobs_by_job_id_resume"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** every try of every task of one job, in topological then try order, archived tries included */
        get: operations["get_orgs_by_org_datasets_by_ds_jobs_by_job_id_tasks"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks/{task_id}/clear": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** clear one task and everything downstream of it, so it re-runs WITHOUT re-running the whole job */
        post: operations["post_orgs_by_org_datasets_by_ds_jobs_by_job_id_tasks_by_task_id_clear"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/labeling/next": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** what to label next */
        get: operations["get_orgs_by_org_datasets_by_ds_labeling_next"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/labels": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the labels a tenant has recorded */
        get: operations["get_orgs_by_org_datasets_by_ds_labels"];
        put?: never;
        /** record a verdict on a pair */
        post: operations["post_orgs_by_org_datasets_by_ds_labels"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/lead-conversions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a dataset's Lead conversion proposals */
        get: operations["get_orgs_by_org_datasets_by_ds_lead_conversions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/lead-conversions/apply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** convert the dataset's approved Leads in Salesforce */
        post: operations["post_orgs_by_org_datasets_by_ds_lead_conversions_apply"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/lead-conversions/decide": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** approve or reject Lead conversions */
        post: operations["post_orgs_by_org_datasets_by_ds_lead_conversions_decide"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/lexicon": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the org's nickname lexicon */
        get: operations["get_orgs_by_org_datasets_by_ds_lexicon"];
        /** replace the org's nickname lexicon */
        put: operations["put_orgs_by_org_datasets_by_ds_lexicon"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/mass-update": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** stage golden field overrides across many entities in one window */
        post: operations["post_orgs_by_org_datasets_by_ds_mass_update"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/match-preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a READ-ONLY score-only match preview (frontend §7.16, `GET /v1/orgs/{org}/datasets/{ds}/match-preview`) */
        get: operations["get_orgs_by_org_datasets_by_ds_match_preview"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/match-scores": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** active pairwise match scores */
        get: operations["get_orgs_by_org_datasets_by_ds_match_scores"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-plans": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** merge plans for entities touched by a merge/member-add */
        get: operations["get_orgs_by_org_datasets_by_ds_merge_plans"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a page of merge previews */
        get: operations["get_orgs_by_org_datasets_by_ds_merge_previews"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/apply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** apply the dataset's APPROVED merge previews to Salesforce */
        post: operations["post_orgs_by_org_datasets_by_ds_merge_previews_apply"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/decide": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** approve or reject several merge previews at once */
        post: operations["post_orgs_by_org_datasets_by_ds_merge_previews_decide"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/generate": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** build merge previews from the dataset's latest results */
        post: operations["post_orgs_by_org_datasets_by_ds_merge_previews_generate"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one merge preview in full, with its history */
        get: operations["get_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/approve": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** approve a merge preview */
        post: operations["post_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_approve"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/reject": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** reject a merge preview */
        post: operations["post_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_reject"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merge-previews/{preview_id}/restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** an applied merge's undo, its steps and conflicts */
        get: operations["get_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_restore"];
        put?: never;
        /** undo an applied merge */
        post: operations["post_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_restore"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/merges": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** merge a GROUP of records from the review dialog */
        post: operations["post_orgs_by_org_datasets_by_ds_merges"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/metrics": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** dashboard counters over the org's lake */
        get: operations["get_orgs_by_org_datasets_by_ds_metrics"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/models": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the tenant's model versions */
        get: operations["get_orgs_by_org_datasets_by_ds_models"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/models/compile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** compile the org's ACTIVE config into a new draft model version */
        post: operations["post_orgs_by_org_datasets_by_ds_models_compile"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/models/versions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** mint a new model version */
        post: operations["post_orgs_by_org_datasets_by_ds_models_versions"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one model version with its document and weights */
        get: operations["get_orgs_by_org_datasets_by_ds_models_by_name_versions_by_version"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}/activate": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** activate a model version */
        post: operations["post_orgs_by_org_datasets_by_ds_models_by_name_versions_by_version_activate"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/models/{name}/versions/{version}/evaluation": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** how a model version scored against its own labels */
        get: operations["get_orgs_by_org_datasets_by_ds_models_by_name_versions_by_version_evaluation"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/profile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a corpus stage's profile */
        get: operations["get_orgs_by_org_datasets_by_ds_profile"];
        put?: never;
        /** profile a corpus stage */
        post: operations["post_orgs_by_org_datasets_by_ds_profile"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/profile/explain": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** narrate a corpus stage's latest profile */
        post: operations["post_orgs_by_org_datasets_by_ds_profile_explain"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/quality": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the corpus's data-quality picture */
        get: operations["get_orgs_by_org_datasets_by_ds_quality"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** standardized source records by `record_key` */
        get: operations["get_orgs_by_org_datasets_by_ds_records"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/delete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** delete a record (spec 2.9) */
        post: operations["post_orgs_by_org_datasets_by_ds_records_delete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/ingest": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** push records as JSON */
        post: operations["post_orgs_by_org_datasets_by_ds_records_ingest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/protect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** pin a record master for its entity */
        post: operations["post_orgs_by_org_datasets_by_ds_records_protect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/suppress": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** exclude a record from golden assembly */
        post: operations["post_orgs_by_org_datasets_by_ds_records_suppress"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/undelete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** retract a record deletion */
        post: operations["post_orgs_by_org_datasets_by_ds_records_undelete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/unmatch": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** unmatch a record from its current group */
        post: operations["post_orgs_by_org_datasets_by_ds_records_unmatch"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/unprotect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** retract a record protection */
        post: operations["post_orgs_by_org_datasets_by_ds_records_unprotect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/unsuppress": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** retract a record suppression */
        post: operations["post_orgs_by_org_datasets_by_ds_records_unsuppress"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/unverify": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** retract a verification */
        post: operations["post_orgs_by_org_datasets_by_ds_records_unverify"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/records/verify": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** verify records or one cell of them (spec 2.9) */
        post: operations["post_orgs_by_org_datasets_by_ds_records_verify"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/resolve": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** resolve an UNSAVED record against the corpus */
        post: operations["post_orgs_by_org_datasets_by_ds_resolve"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** resume a suspended dataset */
        post: operations["post_orgs_by_org_datasets_by_ds_resume"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the open-review queue */
        get: operations["get_orgs_by_org_datasets_by_ds_reviews"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews/bulk-resolve": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** stage many review resolutions in one window */
        post: operations["post_orgs_by_org_datasets_by_ds_reviews_bulk_resolve"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one review by id */
        get: operations["get_orgs_by_org_datasets_by_ds_reviews_by_review_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/merge-group": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the review merge dialog's group */
        get: operations["get_orgs_by_org_datasets_by_ds_reviews_by_review_id_merge_group"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/recommend": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** ask the model about one review pair */
        post: operations["post_orgs_by_org_datasets_by_ds_reviews_by_review_id_recommend"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/resolve": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** stage a review resolution */
        post: operations["post_orgs_by_org_datasets_by_ds_reviews_by_review_id_resolve"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/reviews/{review_id}/undo-ai": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** undo a decision a model made on a review */
        post: operations["post_orgs_by_org_datasets_by_ds_reviews_by_review_id_undo_ai"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/runs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the 20 most recent runs */
        get: operations["get_orgs_by_org_datasets_by_ds_runs"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/runs/{run_id}/entity-events": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** one run's entity events */
        get: operations["get_orgs_by_org_datasets_by_ds_runs_by_run_id_entity_events"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/s3-ingest": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** this tenant's auto-ingest state */
        get: operations["get_orgs_by_org_datasets_by_ds_s3_ingest"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/schedules": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list an org's schedules */
        get: operations["get_orgs_by_org_datasets_by_ds_schedules"];
        put?: never;
        /** create an API-sourced schedule */
        post: operations["post_orgs_by_org_datasets_by_ds_schedules"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/schedules/{schedule_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** delete a schedule */
        delete: operations["delete_orgs_by_org_datasets_by_ds_schedules_by_schedule_id"];
        options?: never;
        head?: never;
        /** enable/disable a schedule */
        patch: operations["patch_orgs_by_org_datasets_by_ds_schedules_by_schedule_id"];
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/segments": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the segments the active config declares */
        get: operations["get_orgs_by_org_datasets_by_ds_segments"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/source-activations": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** accept a source mapping and its CSV as one durable operation */
        post: operations["post_orgs_by_org_datasets_by_ds_source_activations"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/source-activations/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** recover an activation and the status of its work */
        get: operations["get_orgs_by_org_datasets_by_ds_source_activations_by_id"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/source-analysis": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** propose a source's record key, change time, mapping, grain fit and cleanup */
        post: operations["post_orgs_by_org_datasets_by_ds_source_analysis"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/source-drafts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** save a source mapping as a config draft against its reviewed active version */
        post: operations["post_orgs_by_org_datasets_by_ds_source_drafts"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/source-mapping": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** propose a mapping from header names for this dataset's entity type */
        post: operations["post_orgs_by_org_datasets_by_ds_source_mapping"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/sources": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list configured sources in declaration order and suggest a free priority rank */
        get: operations["get_orgs_by_org_datasets_by_ds_sources"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/staged": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** how many steward actions await the next reconcile */
        get: operations["get_orgs_by_org_datasets_by_ds_staged"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/survivorship/preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** preview a draft's golden-record rules against real golden records */
        post: operations["post_orgs_by_org_datasets_by_ds_survivorship_preview"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/survivorship/suggest": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** suggest survivorship rules and a source trust order from each source's field quality */
        post: operations["post_orgs_by_org_datasets_by_ds_survivorship_suggest"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/suspend": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** suspend an active dataset */
        post: operations["post_orgs_by_org_datasets_by_ds_suspend"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/taggings": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** every tagging of one subject kind in one dataset */
        get: operations["get_orgs_by_org_datasets_by_ds_taggings"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/apply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** apply or remove a tag */
        post: operations["post_orgs_by_org_datasets_by_ds_tags_by_tag_id_apply"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/subjects": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** what carries a tag */
        get: operations["get_orgs_by_org_datasets_by_ds_tags_by_tag_id_subjects"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/tags/{tag_id}/unapply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** remove a tag from a subject */
        post: operations["post_orgs_by_org_datasets_by_ds_tags_by_tag_id_unapply"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/transforms/preview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** preview a draft's cleanse rules against a source's real raw values */
        post: operations["post_orgs_by_org_datasets_by_ds_transforms_preview"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/uploads": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** open a resumable upload */
        post: operations["post_orgs_by_org_datasets_by_ds_uploads"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** an upload's state */
        get: operations["get_orgs_by_org_datasets_by_ds_uploads_by_upload_id"];
        put?: never;
        post?: never;
        /** abandon an upload and delete its parts */
        delete: operations["delete_orgs_by_org_datasets_by_ds_uploads_by_upload_id"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}/complete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** finish an upload */
        post: operations["post_orgs_by_org_datasets_by_ds_uploads_by_upload_id_complete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/uploads/{upload_id}/parts/{part}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /** store one part */
        put: operations["put_orgs_by_org_datasets_by_ds_uploads_by_upload_id_parts_by_part"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/upsert-previews": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a dataset's upsert previews */
        get: operations["get_orgs_by_org_datasets_by_ds_upsert_previews"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/upsert-previews/apply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** apply the dataset's approved upserts to Salesforce */
        post: operations["post_orgs_by_org_datasets_by_ds_upsert_previews_apply"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/upsert-previews/decide": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** approve or reject upserts */
        post: operations["post_orgs_by_org_datasets_by_ds_upsert_previews_decide"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/writeback/auto-approval": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the auto-approval rules in force */
        get: operations["get_orgs_by_org_datasets_by_ds_writeback_auto_approval"];
        /** set the auto-approval rule for one connection's object */
        put: operations["put_orgs_by_org_datasets_by_ds_writeback_auto_approval"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/writeback/policies": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** a dataset's active writeback policies */
        get: operations["get_orgs_by_org_datasets_by_ds_writeback_policies"];
        /** set the writeback policy for one connection's object */
        put: operations["put_orgs_by_org_datasets_by_ds_writeback_policies"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/datasets/{ds}/writeback/upsert-policies": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the upsert policies in force */
        get: operations["get_orgs_by_org_datasets_by_ds_writeback_upsert_policies"];
        /** set the upsert policy for one connection's object */
        put: operations["put_orgs_by_org_datasets_by_ds_writeback_upsert_policies"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/resources": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        /** set an org's DuckDB parallelism knobs */
        patch: operations["patch_orgs_by_org_resources"];
        trace?: never;
    };
    "/v1/orgs/{org}/resume": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** resume a suspended org */
        post: operations["post_orgs_by_org_resume"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/suspend": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** suspend an active org */
        post: operations["post_orgs_by_org_suspend"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/tags": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the tenant's tag vocabulary, or the tags on one subject */
        get: operations["get_orgs_by_org_tags"];
        put?: never;
        /** add a label to the vocabulary */
        post: operations["post_orgs_by_org_tags"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/tags/{tag_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** retire a tag */
        delete: operations["delete_orgs_by_org_tags_by_tag_id"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/usage": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the org's usage against its allowance */
        get: operations["get_orgs_by_org_usage"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/webhooks": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** list an org's active webhooks */
        get: operations["get_orgs_by_org_webhooks"];
        put?: never;
        /** register an outbound webhook */
        post: operations["post_orgs_by_org_webhooks"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/webhooks/deliveries": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the delivery log */
        get: operations["get_orgs_by_org_webhooks_deliveries"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/webhooks/events": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** the event types this system can emit */
        get: operations["get_orgs_by_org_webhooks_events"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/orgs/{org}/webhooks/{webhook_id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /** delete a webhook */
        delete: operations["delete_orgs_by_org_webhooks_by_webhook_id"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        /**
         * @description One duplicate group in an **account** dataset; the preview is the golden
         *     company name and domain rather than a person's name and email (#1234).
         */
        AccountDuplicateGroup: {
            /** @description The golden record's company name, when assembled. */
            company_name?: string | null;
            /** @description The golden record's domain, when assembled. */
            domain?: string | null;
            /** @description The resolved entity. */
            entity_id: string;
            /**
             * Format: int64
             * @description The group's confidence (0–100), or null when no member edge is scored.
             */
            group_confidence?: number | null;
            /** @description The strongest-attached member, or null when the group is unscored. */
            master_record_key?: string | null;
            /** @description The comparison fields any within-group edge matched on. */
            matched_fields: string[];
            /** @description Each scored member's attachment confidence (0–100), by member key. */
            member_confidences: {
                [key: string]: number;
            };
            /**
             * Format: int64
             * @description How many source records resolved to it.
             */
            member_count: number;
            /** @description The member records, as `<source_system>:<source_record_id>`, ordered. */
            members: string[];
            /** @description The model versions whose scores link the group, deduplicated. */
            model_versions: string[];
            /** @description Whether a steward asserted or verified the group. */
            verified: boolean;
        };
        /** @description A page of an account dataset's duplicate groups, at a pinned snapshot. */
        AccountDuplicatesPage: {
            items: components["schemas"]["AccountDuplicateGroup"][];
            /** @description Pass as `cursor` for the next page; null on the last page. */
            next_cursor?: string | null;
            /**
             * Format: int64
             * @description The lake snapshot every page of this walk reads; the cursor pins it.
             */
            snapshot: number;
        };
        /** @description An account entity's golden record, as of the pinned snapshot. */
        AccountGolden: {
            addr_city?: string | null;
            addr_postal?: string | null;
            addr_region?: string | null;
            addr_street?: string | null;
            company_name?: string | null;
            domain?: string | null;
            id: string;
            metadata?: unknown;
            phone_e164?: string | null;
            survivorship_version: string;
        };
        /** @description Per-attribute survivorship provenance for a resolved account: which record each surviving value came from. */
        AcctGoldenLineage: {
            /** @description The survivable attribute decided (e.g. company_name, domain, address). */
            attribute: string;
            /**
             * Format: date-time
             * @description Run-logical creation time (the assembling run's clock; the mart is rebuilt whole).
             */
            created_at: string;
            /** @description The resolved account this attribute decision belongs to. */
            entity_id: string;
            /** @description Content-derived row id: sha256('acct_golden_lineage:' || entity_id || ':' || attribute). */
            id: string;
            /** @description The source record that won the attribute. */
            record_key: string;
            /** @description The survivorship rule that selected this value. */
            rule: string;
            /** @description Source-native id of the winning record. */
            source_record_id: string;
            /** @description Source system of the winning record. */
            source_system: string;
            /** @description Survivorship policy version that produced this row. */
            survivorship_version: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time (equals created_at; the mart is rebuilt whole).
             */
            updated_at: string;
        };
        /** @description One resolved account/organization: the surviving value per attribute, at a snapshot. */
        AcctGoldenRecord: {
            /** @description Surviving city of the address. */
            addr_city?: string | null;
            /** @description Surviving postal code of the address. */
            addr_postal?: string | null;
            /** @description Surviving region/state of the address. */
            addr_region?: string | null;
            /** @description Surviving street of the address. */
            addr_street?: string | null;
            /**
             * Format: date-time
             * @description Assembly time of this row (volatile).
             */
            assembled_at: string;
            /** @description Surviving company name. */
            company_name?: string | null;
            /**
             * Format: date-time
             * @description Run-logical creation time (the assembling run's clock; the mart is rebuilt whole).
             */
            created_at: string;
            /** @description Surviving web domain. */
            domain?: string | null;
            /** @description Persistent entity id (deterministic UUIDv7, minted by reconcile); the survivorship key. */
            id: string;
            /** @description Surviving opaque per-source metadata object. */
            metadata?: unknown;
            /** @description Surviving phone number in E.164 form. */
            phone_e164?: string | null;
            /** @description Survivorship policy version that produced this row. */
            survivorship_version: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time (equals created_at; the mart is rebuilt whole).
             */
            updated_at: string;
        };
        /** @description `PATCH /v1/orgs/{org}/allowance`: the allowance now in force. */
        AllowanceSet: {
            name: string;
            /** @description `free`, or null for an operator-set allowance (or none). */
            plan?: string | null;
            /** Format: int64 */
            record_allowance?: number | null;
        };
        /** @description An org-scoped API key: its role and the at-rest hash of the secret. */
        ApiKey: {
            /**
             * Format: date-time
             * @description When the key was issued.
             */
            created_at: string;
            /** @description The key's unique id (UUIDv7, minted at issue). */
            id: string;
            /** @description The tenant the key authenticates. */
            org_id: string;
            /**
             * Format: date-time
             * @description When the key was revoked, if it has been.
             */
            revoked_at?: string | null;
            /** @enum {string} */
            role: "admin" | "steward" | "viewer";
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
        };
        /** @description The org's API keys, newest first, revoked ones included. */
        ApiKeyList: {
            /**
             * @description Metadata only: the wire form has no `key_hash`, and the plaintext was
             *     shown once at mint time and is not stored.
             */
            keys: components["schemas"]["ApiKey"][];
        };
        /**
         * @description A failed attempt's settlement: the archived try and, when the task still
         *     has tries left, the queued successor.
         */
        AttemptRetried: {
            archived: components["schemas"]["TaskInstance"];
            retry?: components["schemas"]["TaskInstance"] | null;
        };
        /**
         * @description The audit ledger, newest first (`auth.py` `audit_rows`); `before_id` is the
         *     keyset cursor. Optional `org` / `action` filters.
         *
         *     Returns `trace_id`, which is the whole point of writing it: the column is the
         *     JOIN KEY to the span store, and a join key no reader can reach is a column
         *     that only looks like attribution. `read/page.sql` has always projected it and
         *     the generated `AuditLog` schema has always declared it — this projection was
         *     the one layer that dropped it, so the OpenAPI document promised a field the
         *     API did not send.
         *
         *     Null for a row no traced request caused, which is permanent for the
         *     dispatcher's own bookkeeping and a CLI. See `er_obs::identity`.
         *
         *     # Errors
         *     Propagates the query error.
         *     One audit-ledger entry as the audit feeds serve it.
         */
        AuditEntry: {
            action: string;
            actor: string;
            /** @description RFC 3339, microseconds. */
            at: string;
            dataset?: string | null;
            detail: unknown;
            /** Format: int64 */
            id: number;
            org?: string | null;
            trace_id?: string | null;
        };
        /** @description The append-only audit ledger: one row per authenticated mutation (actor, action, optional org scope, and structured detail). Append-only constrains writes, not lifetime: rows past the deployment retention window (ER_AUDIT_RETENTION_DAYS, floor 400 days per the infra D-RETENTION decision) are retired by the dispatcher's retention sweep through delete/purge_expired. */
        AuditLog: {
            /** @description The action name (e.g. steward.mass_update). */
            action: string;
            /** @description The principal that performed the action (the signed-in user's email, or an API key id). */
            actor: string;
            /**
             * Format: date-time
             * @description When the audited action occurred.
             */
            at: string;
            /**
             * Format: date-time
             * @description Wall-clock creation time (database default; `at` remains the domain event stamp).
             */
            created_at: string;
            /** @description The dataset the action concerned, by name, when it concerned one — context, like `org`, not a foreign key (this ledger outlives both). */
            dataset?: string | null;
            /** @description Structured detail for the action. */
            detail: unknown;
            /**
             * Format: int64
             * @description Monotonic ledger id (bigserial); the primary key.
             */
            id: number;
            /** @description The tenant the action applies to, if the action is org-scoped. */
            org?: string | null;
            /** @description The W3C trace id (32 lowercase hex) of the request that caused this row, when the caller sent one. The JOIN KEY to the span store: spans carry `trace_id`, so this is what turns `which rows did this session write` into `and here is every SQL statement each one ran`. Stored as the bare id rather than the full `traceparent`, because the parent span id is per-hop and would not join. NULL for an unpropagated or non-HTTP caller — a CLI, the dispatcher's own bookkeeping — which is a real and permanent case, not a gap to backfill. */
            trace_id?: string | null;
            /**
             * Format: date-time
             * @description Wall-clock last-write time (equals created_at; audit rows are append-only).
             */
            updated_at: string;
        };
        /** @description The rules in force. */
        AutoApprovalList: {
            items: components["schemas"]["AutoApprovalView"][];
        };
        /** @description An auto-approval rule revision. */
        AutoApprovalView: {
            connection_id: string;
            /** @description RFC 3339. */
            created_at: string;
            created_by: string;
            enabled: boolean;
            /** @description The revision; auto-approved previews name it as `policy:<id>`. */
            id: string;
            /** Format: int64 */
            max_members: number;
            /** Format: double */
            min_score: number;
            object: string;
        };
        /**
         * @description `GET /v1/orgs/{org}/connections/aws-principal`: who an S3 connection's
         *     role must trust. The trust policy allows `sts:AssumeRole` to `principal`
         *     when `sts:ExternalId` equals the connection's `external_id`.
         */
        AwsPrincipalItem: {
            /**
             * @description The trust policy's `Principal.AWS`: the one role this deployment
             *     assumes a customer's role from, e.g.
             *     `arn:aws:iam::<account>:role/er-prod-connector-pod`.
             */
            principal: string;
            /**
             * @deprecated
             * @description Deprecated: always equal to `principal`. It was the `aws:PrincipalArn`
             *     pattern a trust policy that trusted the whole account had to narrow
             *     with; a policy that trusts `principal` directly needs no such
             *     condition, and one written the older way still names only this role.
             */
            principal_arn_like: string;
        };
        /** @description The outcome of a batch decision, item by item. */
        BatchDecisionOut: {
            results: components["schemas"]["BatchDecisionResult"][];
        };
        /** @description One item of a batch decision. */
        BatchDecisionResult: {
            /** @description Why it was refused, when it was. */
            detail?: string | null;
            id: string;
            /** @description The preview's state after, when decided. */
            preview_status?: string | null;
            /**
             * Format: int32
             * @description The HTTP status the single-item route would have answered.
             */
            status: number;
        };
        /** @description One binding of a dataset. */
        BindingItem: {
            /** @description Source: the cron, or `continuous`. */
            cadence?: string | null;
            connection_id: string;
            /** Format: date-time */
            created_at: string;
            /** @description The dataset, by name. */
            dataset: string;
            /** @description `ingress` or `egress`. */
            direction: string;
            /** @description Destination: the file format. */
            format?: string | null;
            id: string;
            last_delivery?: components["schemas"]["LastDelivery"] | null;
            /** @description Destination: the key template under the connection's prefix. */
            path_template?: string | null;
            /** @description The connection's provider: `s3` or `salesforce`. */
            provider: string;
            /** @description Source: what is read. */
            read?: unknown;
            /** @description Destination: the result kinds delivered. */
            result_kinds?: string[] | null;
            /** @description Source: the `extract` schedule a cron cadence owns. */
            schedule_id?: string | null;
            /** @description Source: the config source fed. */
            source?: string | null;
            /** @description Destination: `after_run` or a cron. */
            trigger?: string | null;
        };
        /** @description What a run would cost, before running it. */
        BlockingEstimate: {
            /**
             * Format: int64
             * @description What the declared rules actually generate: the number that decides the
             *     run's cost.
             */
            candidate_pairs: number;
            largest_blocks: components["schemas"]["LargestBlockEstimate"][];
            per_rule: components["schemas"]["BlockingRuleEstimate"][];
            /**
             * Format: int64
             * @description Every pair the corpus could produce — what resolution would cost with no
             *     blocking at all.
             */
            total_possible_pairs: number;
        };
        /** @description One blocking rule's contribution to the candidate set. */
        BlockingRuleEstimate: {
            blocking_rule: string;
            /** Format: int64 */
            cumulative_pairs: number;
            /**
             * @description Whether this rule's largest blocks could be enumerated. False for a rule
             *     carrying a filter condition, which has no block breakdown at all.
             *
             *     On the wire because the alternative is silence: with no flag, a rule
             *     that CANNOT be broken down looks exactly like one that was examined and
             *     found to have no large blocks, which reads as reassurance about a rule
             *     nobody measured.
             */
            has_block_breakdown: boolean;
            /**
             * Format: int64
             * @description Pairs this rule adds that no earlier rule already generated — the number
             *     that says whether the rule is pulling its weight.
             */
            marginal_pairs: number;
            /** Format: int64 */
            match_key: number;
        };
        /** @description What an equi-join on one column would cost as a blocking key, measured against the corpus rather than inferred from a model. Blocking decides the entire cost of a run, and it is chosen before anything is trained — so the question has to be answerable with no model at all, which is why these numbers come from a GROUP BY over the data and not from a settings document. */
        CandidateKey: {
            /**
             * Format: int64
             * @description Rows where every key column is non-null — the only rows this key can block, because an equality is never true of a NULL.
             */
            covered_rows: number;
            /**
             * Format: date-time
             * @description Run-logical creation time.
             */
            created_at: string;
            /**
             * Format: int64
             * @description Distinct key values among the covered rows. The block count: more blocks of fewer rows each is what makes a key cheap.
             */
            distinct_values: number;
            /**
             * Format: double
             * @description Shannon entropy of the key's value distribution, in bits. In bits so it is directly comparable with the compiler's match-weight scale, which is also in bits — one unit across both halves of the system.
             */
            entropy_bits: number;
            /**
             * Format: int64
             * @description Pairs an equi-join on this key generates, exactly: the sum of C(n, 2) over the value groups. For a rule used FIRST, with nothing preceding it to dedup against, this equals the marginal comparison count a trained model's own counter reports — which is what the engine's golden test asserts, so the cheap path cannot drift from the expensive one.
             */
            expected_pairs: number;
            /** @description Content-derived row id: sha256('candidate_keys:' || profile_run_id || ':' || key_columns). */
            id: string;
            /** @description The key's columns, joined by the unit-separator character (chr(31)) — one name for a single-column key, several for a composite. A delimiter rather than a list because this column is in the natural key, and DuckLake has no list equality to MERGE on; chr(31) specifically because it cannot occur in a column name. */
            key_columns: string;
            /**
             * Format: int64
             * @description Pairs contributed by the single largest block. The number that catches a key which looks affordable in total and is actually dominated by one value — the classic shape being a placeholder, where every record with a blank-but-present field lands in one enormous block.
             */
            largest_block_pairs: number;
            /**
             * Format: int64
             * @description Rows in that largest block.
             */
            largest_block_rows: number;
            /**
             * Format: double
             * @description The share of ALL corpus pairs this key can never reach because one endpoint or the other is NULL: `1 - (covered_rows / rows)^2`. The square is the part that surprises people — a key on a column that is 60% populated reaches only 36% of pairs — and it is why a cheap key is so often cheap for the wrong reason. Stored beside the cost so the trade is visible rather than implied.
             */
            pair_loss_from_nulls: number;
            /** @description The profile run that measured this key. Named for the relation it points at, per the foreign-key convention; no `references` is declared because DuckLake enforces no foreign keys (V11). */
            profile_run_id: string;
            /**
             * Format: int64
             * @description Rows in the profiled corpus, carried so `expected_pairs` can be read as a share without a second lookup. Named row_count rather than rows because `rows` is reserved in DuckDB and a column called that cannot be selected unquoted.
             */
            row_count: number;
            /**
             * Format: date-time
             * @description Run-logical last-write time.
             */
            updated_at: string;
        };
        /** @description One measured candidate blocking key, cheapest first. */
        CandidateKeyItem: {
            /** Format: int64 */
            covered_rows: number;
            /** Format: int64 */
            distinct_values: number;
            /** Format: double */
            entropy_bits: number;
            /** Format: int64 */
            expected_pairs: number;
            key_columns: string[];
            /** Format: int64 */
            largest_block_pairs: number;
            /** Format: int64 */
            largest_block_rows: number;
            /** Format: double */
            pair_loss_from_nulls: number;
            /** Format: int64 */
            row_count: number;
        };
        /**
         * @description A task clear and what each of its arms did: the body of
         *     `POST …/jobs/{job_id}/tasks/{task_id}/clear`. Fields are in the order the
         *     `json!` object this replaced emitted them, which serde_json sorts.
         */
        ClearAccepted: {
            cleared: string[];
            demanded_upstream: string[];
            reopened: boolean;
            reset: number;
            restarting: number;
            rotated: number;
        };
        /** @description One column's shape within one profile run: how full it is, how many distinct values it holds, how long its values are, what types they parse as, and its most frequent values. One row per column rather than per value, because the lake schema language cannot express a partition (there is no partition_by field) and a per-value table would grow with the corpus instead of with the schema. */
        ColumnProfile: {
            /**
             * Format: int64
             * @description Rows where the column is present but empty once trimmed. Counted apart from NULL because ingest lands every delivered value as a JSON string, so an empty cell arrives as '' and is not NULL — a fill rate treating the two alike reports a column as populated when every value in it is blank.
             */
            blank_count: number;
            /**
             * Format: int64
             * @description Non-null values that parse as an integer.
             */
            cast_bigint: number;
            /**
             * Format: int64
             * @description Non-null values that parse as a boolean.
             */
            cast_boolean: number;
            /**
             * Format: int64
             * @description Non-null values that parse as a date. This is the whole of type detection here: ingest stores every delivered value as text, so the declared type says nothing about content and conformance is the only evidence of what a column actually holds.
             */
            cast_date: number;
            /**
             * Format: int64
             * @description Non-null values that parse as a double.
             */
            cast_double: number;
            /**
             * Format: int64
             * @description Non-null values that parse as a timestamp.
             */
            cast_timestamp: number;
            /** @description The profiled column, as named in the corpus stage. */
            column_name: string;
            /**
             * Format: date-time
             * @description Run-logical creation time.
             */
            created_at: string;
            /**
             * Format: int64
             * @description HyperLogLog estimate of distinct values. Always present because it is cheap, and always approximate: measured on a fixture of 1000 genuinely distinct ids it returns 978, so it is wrong in both directions and must never settle a uniqueness question on its own.
             */
            distinct_approx: number;
            /**
             * Format: int64
             * @description Exact distinct count, NULL when it was not requested. The expensive one (a per-column sort), and the only one a uniqueness verdict may be read from.
             */
            distinct_exact?: number | null;
            /**
             * Format: int64
             * @description Exact distinct count after lowercasing, trimming and collapsing internal whitespace; NULL when not requested. Materially below distinct_exact is the signal that a column needs standardizing before it is compared, which is otherwise invisible — the raw count looks healthy precisely because the variants are counted as distinct values.
             */
            distinct_normalized?: number | null;
            /**
             * Format: double
             * @description Shannon entropy of the value distribution, in bits. Reported in bits so it is directly comparable with the compiler's match-weight scale, which is also in bits — one unit across both halves of the system. A low value means one or two values dominate, which makes the column a poor blocking key however full it is.
             */
            entropy_bits?: number | null;
            /** @description Content-derived row id: sha256('column_profiles:' || profile_run_id || ':' || column_name). */
            id: string;
            /**
             * Format: double
             * @description Mean trimmed value length.
             */
            len_avg?: number | null;
            /**
             * Format: int64
             * @description Longest trimmed value length. A value at a round number here is the signature of upstream truncation.
             */
            len_max?: number | null;
            /**
             * Format: int64
             * @description Shortest trimmed value length. NULL for an all-NULL column, where a length has no meaning.
             */
            len_min?: number | null;
            /**
             * Format: int64
             * @description Approximate median trimmed length.
             */
            len_p50?: number | null;
            /**
             * Format: int64
             * @description Approximate 95th-percentile trimmed length. Read against len_max it separates a long tail from a single outlier.
             */
            len_p95?: number | null;
            /** @description Lexically largest trimmed value. */
            lex_max?: string | null;
            /** @description Lexically smallest trimmed value. */
            lex_min?: string | null;
            /**
             * Format: int64
             * @description Rows where the column is not NULL.
             */
            non_null_count: number;
            /**
             * Format: double
             * @description Mean of the values that parse as numbers.
             */
            num_avg?: number | null;
            /**
             * Format: double
             * @description Largest value that parses as a number, NULL when none does.
             */
            num_max?: number | null;
            /**
             * Format: double
             * @description Smallest value that parses as a number, NULL when none does.
             */
            num_min?: number | null;
            /**
             * Format: double
             * @description Sample standard deviation of the values that parse as numbers. NULL for fewer than two such values, where it is undefined rather than zero.
             */
            num_std?: number | null;
            /** @description The profile run this column belongs to. Named for the relation it points at, per the foreign-key convention, but no `references` is declared because DuckLake enforces no foreign keys (V11) and declaring one would claim a guarantee the lake does not provide. */
            profile_run_id: string;
            /**
             * Format: int64
             * @description Rows read for this column (the sampled count when sampling was on).
             */
            row_count: number;
            /** @description The most frequent values with their counts and shares, bounded to a small k. Bounded because this is a per-column row: an unbounded list would put the corpus inside the profile. NOTE for consumers: these are REAL VALUES — live emails and phone numbers — so they are the one field here that carries personal data and must be role-gated before display and never sent to a model. */
            top_values?: unknown;
            /**
             * Format: int64
             * @description Rows in the corpus whether or not they were sampled, so a sampled figure can be scaled and labelled honestly.
             */
            total_row_count: number;
            /**
             * Format: date-time
             * @description Run-logical last-write time.
             */
            updated_at: string;
        };
        /** @description Golden-record completeness: overall and per survivable column. */
        Completeness: {
            /** @description Non-null fraction per golden column. */
            by_attribute: {
                [key: string]: number;
            };
            /** Format: double */
            overall: number;
        };
        /** @description `POST …/config/versions`: the draft just stored. */
        ConfigDraftCreated: {
            config_hash: string;
            org: string;
            /** @description Always `draft`. */
            state: string;
            /** Format: int64 */
            version: number;
        };
        /** @description `POST …/config/explain`: a rule in plain language. */
        ConfigExplainOut: {
            /**
             * @description Null, or why there is no explanation (`refused`, `truncated`,
             *     `unusable`).
             */
            abstention?: string | null;
            block: string;
            /** @description Two short paragraphs at most; null when the model abstained. */
            explanation?: string | null;
            model: string;
        };
        /**
         * @description `POST …/config/draft` and `POST …/config/starter`: YAML for a person to
         *     review and store as a draft version, never published here.
         */
        ConfigProposalOut: {
            /**
             * @description Whether there is anything to store. False when the model left the
             *     config unchanged — what it is asked to do with an ambiguous request —
             *     and `summary` then says why.
             */
            drafted: boolean;
            model: string;
            summary: string;
            /**
             * @description For a draft, the whole updated document; for a starter, a fragment
             *     holding `blocking`, `comparisons` and `thresholds` only. Null when not
             *     drafted.
             */
            yaml?: string | null;
        };
        /**
         * @description `POST …/config/versions/{version}/publish`: what the publish changed and
         *     queued.
         */
        ConfigPublished: {
            /**
             * @description What the latest profile says about the config that just went live:
             *     advice, never a refusal.
             */
            advisories: string[];
            changed_blocks: string[];
            /** @description The rebuild jobs the tier queued, in order. */
            jobs_enqueued: string[];
            org: string;
            published_by: string;
            /** @description The rebuild tier the changed blocks required. */
            tier?: string | null;
            /** Format: int64 */
            version: number;
        };
        /**
         * @description `POST …/config/validate`: what publishing this document would do, decided
         *     without storing or publishing anything.
         */
        ConfigValidation: {
            /** @description The top-level blocks that differ from the active config. */
            changed_blocks: string[];
            /**
             * @description The canonical document's hash, the value a run records as the config
             *     it executed under; null when the YAML does not load.
             */
            config_hash?: string | null;
            /**
             * @description Each source checked against the dataset's grain — its record key, its
             *     mapping and how many rows its latest delivery carries per entity
             *     (#1612). A `blocking` finding is also listed in `problems` and makes the
             *     document invalid; the rest are advisory.
             */
            findings: components["schemas"]["SourceFinding"][];
            /** @description Every reason publish would refuse it, each naming what to change. */
            problems: string[];
            /**
             * @description The rebuild tier publish would queue (`A`, `B` or `C`), versus the
             *     dataset's active config; null when nothing that matters changed.
             */
            tier?: string | null;
            /** @description True when publish would accept the document as written. */
            valid: boolean;
        };
        /** @description A versioned config document for a tenant: its YAML, hash and publish state. */
        ConfigVersion: {
            /** @description Hash of the canonicalized config. */
            config_hash: string;
            /**
             * Format: date-time
             * @description When the version was created.
             */
            created_at: string;
            /** @description Principal that created the version. */
            created_by: string;
            /** @description The dataset this config version belongs to. Part of the natural key: rows belong to a dataset, not to the org at large. */
            dataset_id: string;
            /** @description The version row's unique id (UUIDv7, minted at draft). */
            id: string;
            /** @description The tenant this config version belongs to. */
            org_id: string;
            /**
             * Format: date-time
             * @description When the version was published, if it has been.
             */
            published_at?: string | null;
            /** @enum {string} */
            state: "draft" | "published";
            /** @description Optional service tier label. */
            tier?: string | null;
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
            /**
             * Format: int64
             * @description The monotonic version number within the tenant.
             */
            version: number;
            /** @description The config document source. */
            yaml: string;
        };
        /** @description One config version in the history list: the view without its YAML. */
        ConfigVersionItem: {
            config_hash: string;
            created_at: string;
            created_by: string;
            published_at?: string | null;
            state: string;
            tier?: string | null;
            /** Format: int64 */
            version: number;
        };
        /**
         * @description JSON of a full config-version detail.
         *     One config version with its YAML body.
         */
        ConfigVersionView: {
            config_hash: string;
            created_at: string;
            created_by: string;
            published_at?: string | null;
            /** @description `draft`, `published` or `superseded`. */
            state: string;
            /** @description The rebuild tier the publish chose; null until published. */
            tier?: string | null;
            /** Format: int64 */
            version: number;
            yaml: string;
        };
        ConfiguredSource: {
            /** @description Latest durable activation for this source, available after a new session signs in. */
            last_activation_id?: string | null;
            name: string;
            /** Format: int64 */
            priority_rank: number | null;
        };
        ConfiguredSources: {
            /** Format: int64 */
            config_version: number;
            /**
             * Format: int64
             * @description Lowest available positive priority rank in this version.
             */
            next_priority_rank: number;
            sources: components["schemas"]["ConfiguredSource"][];
        };
        /**
         * @description Precision, recall, F1 and accuracy from a confusion matrix, or `Null` for any
         *     ratio whose denominator is zero.
         *
         *     Null rather than `0.0`, which is O7a's rule and matters more here than on a
         *     dashboard tile: a precision of 0.0 says "the model got every positive wrong",
         *     while a null says "it made no positive predictions on this label set". Those
         *     are opposite conclusions and a steward acts differently on each.
         *     A confusion matrix and its rates; a rate is null when its denominator is 0.
         */
        ConfusionMetrics: {
            /** Format: double */
            accuracy?: number | null;
            /**
             * Format: double
             * @description Null when either precision or recall is, rather than 0.
             */
            f1?: number | null;
            /** Format: int64 */
            fn: number;
            /** Format: int64 */
            fp: number;
            /** Format: double */
            precision?: number | null;
            /** Format: double */
            recall?: number | null;
            /** Format: int64 */
            tn: number;
            /** Format: int64 */
            tp: number;
        };
        /** @description One connection, without its credentials. */
        ConnectionItem: {
            active: boolean;
            /** @description Salesforce only: the REST version segment. */
            api_version?: string | null;
            /** @description Salesforce only: the OAuth flow. */
            auth_kind?: string | null;
            /** Format: date-time */
            created_at: string;
            /** @description What this connection may carry: `ingress`, `egress` or both. */
            directions: string[];
            /** @description The human label, when one was given. */
            display_name?: string | null;
            id: string;
            /**
             * @description Salesforce only (`null` otherwise): the My Domain URL. The listing
             *     served exactly these Salesforce fields before connections were
             *     generic, so they stay where its clients read them; `settings` carries
             *     them too.
             */
            instance_url?: string | null;
            /** @description What it found. */
            last_check_detail?: string | null;
            /** @description Whether it succeeded. */
            last_check_ok?: boolean | null;
            /**
             * Format: date-time
             * @description When `POST …/test` last ran.
             */
            last_checked_at?: string | null;
            name: string;
            /** @description `s3` or `salesforce`. */
            provider: string;
            /** @description The provider's non-secret settings. Never a credential. */
            settings: unknown;
        };
        /** @description `POST /v1/orgs/{org}/connections/{connection_id}/test`: what the test found. */
        ConnectionTested: {
            /**
             * @description What happened, in words: statuses, error classes and the action a
             *     provider refused, never a credential or a raw provider response.
             */
            detail: string;
            id: string;
            ok: boolean;
        };
        /**
         * @description One CONTRADICTION-1 finding: a `never` pair forced together by `always`
         *     rules, so the next reconcile cannot honour both.
         */
        ContradictionItem: {
            /** @description The `always` rules whose closure joins the pair. */
            always_assertion_ids: string[];
            /** @description Every record in that `always` closure, ascending. */
            component: string[];
            never_assertion_id: string;
            rec_a_key: string;
            rec_b_key: string;
        };
        /** @description `GET …/assertions/contradictions`: every active contradiction. */
        ContradictionList: {
            contradictions: components["schemas"]["ContradictionItem"][];
        };
        /** @description One step of the precision/recall trade-off curve. */
        CurvePoint: components["schemas"]["ConfusionMetrics"] & {
            /** Format: double */
            threshold: number;
        };
        /** @description `GET …/data-quality`: the composite score and its four inputs. */
        DataQuality: {
            completeness: components["schemas"]["Completeness"];
            /**
             * Format: double
             * @description The mean of completeness and the complements of the three rates.
             */
            dq_score: number;
            /** Format: double */
            duplicate_rate: number;
            /** Format: int64 */
            entities: number;
            /** Format: double */
            junk_rate: number;
            /** Format: int64 */
            records: number;
            /** Format: int64 */
            snapshot: number;
            /** Format: int64 */
            stale_days: number;
            /** Format: double */
            stale_rate: number;
        };
        /** @description One of a tenant's resolution domains: its own lake location, config pointer, entity type and lifecycle state. The lake env points at a DuckLake catalog of its own (a METADATA_SCHEMA inside the org's metadata database, or a file catalog locally), so two datasets never share tables. */
        Dataset: {
            /**
             * Format: int64
             * @description The currently published config version, if any.
             */
            active_config_version?: number | null;
            /** @description Path to the dataset's config document. */
            config_path: string;
            /**
             * Format: date-time
             * @description When the dataset was created.
             */
            created_at: string;
            /** @description Optional human label; the name stays the stable routing handle. */
            display_name?: string | null;
            /** @description Delivery landing directory; one `<source>.csv` per config source. */
            drop_root?: string | null;
            /** @enum {string} */
            entity_type: "person" | "account";
            /** @description Lake connection env (catalog, catalog schema, data path, config/model/TF/lexicon paths). Handed to the engine verbatim; the derived location keys always win over operator extras. */
            env: unknown;
            /** @description The dataset's unique id (UUIDv7, minted at creation). */
            id: string;
            /** @description The dataset's name, unique within its org (the routing handle; URLs are name-based, same slug grammar as an org name). The migration sweep names every existing org's one dataset `default`. */
            name: string;
            /** @description The tenant this dataset belongs to. */
            org_id: string;
            /** @description Bucket the auto-ingest poller watches for this dataset. Null means auto-ingest is off — the feature has to be opted into, because a poller that starts reading a bucket nobody pointed at it would be ingesting data on its own initiative. */
            s3_ingest_bucket?: string | null;
            /** @description Key prefix under `s3_ingest_bucket`, with one directory per config source beneath it. A column rather than a key in `env` deliberately, for the same reason as the org's: `env` is handed to the engine subprocess, while this is read by the control plane itself. */
            s3_ingest_prefix?: string | null;
            /** @description True for a sample dataset loaded by the founder tour (#1787): its records are left out of the org's record allowance, up to the bundled sample's size org-wide, and any beyond that count. Set only at creation and only by the operator token, because a flag a tenant could set would be unlimited free records. NULL (every dataset before #1787, and every ordinary one) is not a sample. Nullable with no default so the reconciler adds it to a live store as a safe change. */
            sample?: boolean | null;
            /** @enum {string} */
            state: "provisioning" | "active" | "suspended" | "purging";
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
        };
        /** @description A dataset created directly: `POST /v1/orgs/{org}/datasets` (201). */
        DatasetCreated: {
            name: string;
            state: string;
        };
        /** @description A dataset accepted for provisioning: `POST /v1/orgs/{org}/datasets` (202). */
        DatasetProvisioning: {
            job_id: string;
            name: string;
            state: string;
        };
        /** @description One dataset's share of an org's usage. */
        DatasetUsage: {
            name: string;
            /**
             * Format: int64
             * @description Connected records: standardized source records at `snapshot`.
             */
            records: number;
            /**
             * @description The founder tour's sample (#1787): these records count toward the
             *     org's `records` only past `SAMPLE_RECORDS`, org-wide.
             */
            sample: boolean;
            /**
             * Format: int64
             * @description The lake snapshot counted; null for a dataset with no lake yet.
             */
            snapshot?: number | null;
        };
        /**
         * @description One dataset: the body of `GET`/`PATCH /v1/orgs/{org}/datasets/{ds}` and an
         *     item of `GET /v1/orgs/{org}/datasets`.
         */
        DatasetView: {
            /** Format: int64 */
            active_config_version?: number | null;
            created_at: string;
            display_name?: string | null;
            entity_type: string;
            name: string;
            /**
             * @description True for the founder tour's sample dataset (#1787): its records are
             *     left out of the org's record allowance, up to the bundled sample's
             *     size. Set at creation by the operator only.
             */
            sample: boolean;
            state: string;
            updated_at: string;
        };
        /** @description A delete's outcome: false when there was nothing (of this org's) to delete. */
        Deleted: {
            deleted: boolean;
        };
        /**
         * @description `202` from a source delivery: the published delivery and the run queued
         *     to consume it.
         */
        DeliveryAccepted: {
            delivery_id: string;
            job: components["schemas"]["Job"];
        };
        /** @description One kind a delivery did not deliver. */
        DeliveryFailureSummary: {
            error_class?: string | null;
            kind: string;
        };
        /**
         * @description One row of a destination's delivery journal (#1607): one result kind of one
         *     run, at most once per destination.
         */
        DeliveryItem: {
            /**
             * Format: int64
             * @description Settled attempts, sent or failed.
             */
            attempts: number;
            binding_id: string;
            /** Format: int64 */
            bytes?: number | null;
            /**
             * Format: int64
             * @description The dataset's published config version when the delivery was queued.
             */
            config_version?: number | null;
            connection_id: string;
            created_at: string;
            /**
             * @description Why the last attempt failed: `access` (the destination refused this
             *     system — the connection's health says so too), `transient`,
             *     `conflict` (another delivery's object holds the key; it is never
             *     overwritten), `precondition` or `internal`.
             */
            error_class?: string | null;
            error_detail?: string | null;
            /** @description `csv`, `jsonl` or `parquet`. */
            format: string;
            /**
             * @description The journal row's id. The object it wrote carries it in its metadata
             *     (`x-amz-meta-er-delivery-id`), and so does its manifest.
             */
            id: string;
            /** @description The `deliver` job that last tried it. */
            job_id?: string | null;
            /** @description The key under the connection's bucket. */
            key?: string | null;
            /** @description `golden`, `duplicates`, `lineage` or `entity_events`. */
            kind: string;
            /** @description `s3://<bucket>/<key>`. */
            location?: string | null;
            /**
             * @description `s3://<bucket>/<key>.manifest.json`, once sent: the run, snapshot,
             *     config version, row count and SHA-256 of the object.
             */
            manifest?: string | null;
            /** Format: int64 */
            rows?: number | null;
            /** @description The run delivered (its job id). */
            run_id: string;
            sent_at?: string | null;
            /** @description Hex SHA-256 of the object, once sent. */
            sha256?: string | null;
            /**
             * Format: int64
             * @description The lake snapshot every delivered row is as of.
             */
            snapshot: number;
            /**
             * @description `queued`, `sent` (terminal: the object and its manifest are in place)
             *     or `failed` (retry with `POST …/deliveries`).
             */
            state: string;
            /** @description What first queued it: `after_run`, `schedule` or `manual`. */
            trigger: string;
            updated_at: string;
        };
        /** @description A delivery accepted. */
        DeliveryQueued: {
            /** @description The `deliver` job; `GET …/jobs/{job_id}` follows it. */
            job_id: string;
            /** @description The run it delivers. */
            run_id: string;
            state: string;
        };
        /** @description `202` from `POST /v1/email`: queued for delivery. Deliberately empty. */
        EmailAccepted: Record<string, never>;
        /**
         * @description `POST …/golden-records/{entity_id}/enrich`: proposed fills and
         *     normalizations for one golden record. Nothing is applied.
         */
        EnrichOut: {
            model: string;
            /** @description True when the model declined; `suggestions` is then empty. */
            refused: boolean;
            suggestions: components["schemas"]["EnrichSuggestionOut"][];
        };
        /** @description One enrichment suggestion. */
        EnrichSuggestionOut: {
            /** @description The golden field: one of the fields `override_field` accepts. */
            field: string;
            reason: string;
            /** @description The proposed value; never empty and never the current one. */
            value: string;
        };
        /** @description One event in an entity's history. */
        EntityEventItem: {
            details: unknown;
            event_type: string;
            id: string;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            occurred_at: string;
            run_id: string;
            /** Format: int64 */
            seq: number;
        };
        /** @description A relationship between two resolved entities that is NOT a merge: a household, a corporate hierarchy, a 'these are related but distinct' note. The product has one answer to 'these two records belong together' — merge them — and that answer is wrong for a husband and wife at one address, or a subsidiary and its parent. Merging them loses the distinction and no later run can recover it; refusing to record anything loses the relationship. A link records it without collapsing either side. */
        EntityLink: {
            /** @description The entity on the member side — the person in the household, the subsidiary. */
            child_entity_id: string;
            /**
             * Format: date-time
             * @description When the link was created.
             */
            created_at: string;
            /** @description The actor that created the link. */
            created_by: string;
            /** @description The dataset whose entities this link relates — entity ids are lake-local. */
            dataset_id: string;
            /** @description The link's unique id (UUIDv7, minted by the application). */
            id: string;
            /** @enum {string} */
            kind: "household" | "company" | "related";
            /** @description Optional free text — why this link exists, in the words of whoever made it. */
            note?: string | null;
            /** @description The tenant. Every read is scoped by it. */
            org_id: string;
            /** @enum {string} */
            origin: "manual" | "rule" | "llm";
            /** @description The entity on the owning side — the household, the parent company. Deliberately NOT a foreign key, for the reason `taggings.subject_id` gives: an entity lives in the LAKE and this table is Postgres, so a database-level reference would point at a row this store does not own. The id is stable across runs because reconcile carries ids forward by membership overlap (INV-PERM) rather than re-deriving them, and an entity that loses that contest records `merged_into` — so a link survives its entity gaining members, and a merged-away side is followable rather than dangling. */
            parent_entity_id: string;
            /**
             * Format: date-time
             * @description When it was last changed.
             */
            updated_at: string;
        };
        /** @description `DELETE …/entity-links/{link_id}`: the id of the link removed. */
        EntityLinkDeleted: {
            deleted: string;
        };
        /** @description `GET …/entities/{entity_id}/links`: the entity's links, either direction. */
        EntityLinkList: {
            items: components["schemas"]["EntityLink"][];
        };
        /** @description One member record of an entity, with its active steward flags. */
        EntityMember: {
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            assigned_at: string;
            /**
             * @description An active `protect` overlay: the record is master for its entity and
             *     cannot be deleted or unmatch-peeled until unprotected.
             */
            protected: boolean;
            record_key: string;
            run_id: string;
            source_record_id: string;
            source_system: string;
            /** @description An active whole-row steward verification. */
            verified: boolean;
        };
        /** @description Which labels the evaluation could and could not use. */
        EvaluationCounts: {
            evaluable: number;
            labels_for_version: number;
            no_score: number;
            not_a_verdict: number;
        };
        /** @description `GET …/golden-records/{entity_id}`: one resolved entity, snapshot-pinned. */
        GoldenDetail: {
            events: components["schemas"]["EntityEventItem"][];
            golden: components["schemas"]["GoldenRow"];
            lineage: components["schemas"]["LineageItem"][];
            members: components["schemas"]["EntityMember"][];
        };
        /** @description Per-attribute survivorship provenance: which record each surviving golden value came from. */
        GoldenLineage: {
            /** @description The survivable attribute decided (e.g. given_name, email, address). */
            attribute: string;
            /**
             * Format: date-time
             * @description Run-logical creation time (the assembling run's clock; the mart is rebuilt whole).
             */
            created_at: string;
            /** @description The resolved entity this attribute decision belongs to. */
            entity_id: string;
            /** @description Content-derived row id: sha256('golden_lineage:' || entity_id || ':' || attribute). */
            id: string;
            /** @description The source record that won the attribute. */
            record_key: string;
            /** @description The survivorship rule that selected this value. */
            rule: string;
            /** @description Source-native id of the winning record. */
            source_record_id: string;
            /** @description Source system of the winning record. */
            source_system: string;
            /** @description Survivorship policy version that produced this row. */
            survivorship_version: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time (equals created_at; the mart is rebuilt whole).
             */
            updated_at: string;
        };
        /** @description One resolved person: the surviving value per attribute, at a snapshot. */
        GoldenRecord: {
            /** @description Surviving city of the address. */
            addr_city?: string | null;
            /** @description Surviving street number of the address. */
            addr_number?: string | null;
            /** @description Surviving postal code of the address. */
            addr_postal?: string | null;
            /** @description Surviving region/state of the address. */
            addr_region?: string | null;
            /** @description Surviving street name of the address. */
            addr_street?: string | null;
            /** @description Surviving unit/apartment of the address. */
            addr_unit?: string | null;
            /**
             * Format: date-time
             * @description Assembly time of this row (volatile; excluded from determinism comparisons).
             */
            assembled_at: string;
            /**
             * Format: date
             * @description Surviving birth date.
             */
            birth_date?: string | null;
            /**
             * Format: date-time
             * @description Run-logical creation time (the assembling run's clock; the mart is rebuilt whole).
             */
            created_at: string;
            /** @description Surviving email address. */
            email?: string | null;
            /** @description Surviving family name. */
            family_name?: string | null;
            /** @description Surviving given name. */
            given_name?: string | null;
            /** @description Persistent entity id (deterministic UUIDv7, minted by reconcile); the survivorship key. */
            id: string;
            /** @description Surviving opaque per-source metadata object. */
            metadata?: unknown;
            /** @description Surviving phone number in E.164 form. */
            phone_e164?: string | null;
            /** @description Survivorship policy version that produced this row. */
            survivorship_version: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time (equals created_at; the mart is rebuilt whole).
             */
            updated_at: string;
        };
        /** @description The golden record of whichever entity type the dataset resolves. */
        GoldenRow: components["schemas"]["PersonGolden"] | components["schemas"]["AccountGolden"];
        /** @description One ingest-batch receipt: what a delivery did to the corpus. */
        ImportReceipt: {
            /** Format: int64 */
            changed_count: number;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            created_at: string;
            full_refresh_keys: boolean;
            id: string;
            /** Format: int64 */
            matched_count?: number | null;
            /** Format: int64 */
            new_count: number;
            path: string;
            /** Format: int64 */
            resurrected_count: number;
            /** Format: int64 */
            review_count?: number | null;
            run_id: string;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            screened_at?: string | null;
            source_system: string;
            /** Format: int64 */
            tombstone_count: number;
            /** Format: int64 */
            unchanged_count: number;
            /** Format: int64 */
            unmatched_count?: number | null;
        };
        /** @description One delivery receipt (S4.1): per-source landing counts for a batch, including tombstones and resurrections. */
        IngestBatch: {
            /**
             * Format: int64
             * @description Rows superseding a key with new content.
             */
            changed_count: number;
            /**
             * Format: date-time
             * @description Creation stamp (the run's logical timestamp).
             */
            created_at: string;
            /** @description Whether the delivery tombstoned omitted keys. */
            full_refresh_keys: boolean;
            /** @description The delivery batch's unique id (caller-supplied per delivery). */
            id: string;
            /**
             * Format: int64
             * @description Screening (E9b): delivered records that joined an existing entity — their best active score reached `thresholds.auto_merge`. NULL means the delivery was never screened, which is the honest answer for a run that scored nothing (a correction pass, or a rebuild with `skip_ingest`); 0 means it was screened and nothing matched.
             */
            matched_count?: number | null;
            /**
             * Format: int64
             * @description Rows landing a brand-new key.
             */
            new_count: number;
            /** @description The delivered file's path. */
            path: string;
            /**
             * Format: int64
             * @description Previously tombstoned keys that returned.
             */
            resurrected_count: number;
            /**
             * Format: int64
             * @description Screening (E9b): delivered records whose best active score landed in the gray band — at or above `review_low` but below `auto_merge`. These are the ones a steward has to decide.
             */
            review_count?: number | null;
            /** @description The run that wrote this row. */
            run_id: string;
            /**
             * Format: date-time
             * @description When the delivery was screened, NULL if it was not. Separate from the counts so that `screened with everything unmatched` (counts 0/0/N) is distinguishable from `never screened` (all NULL) without reading three columns.
             */
            screened_at?: string | null;
            /** @description The delivering source system. */
            source_system: string;
            /**
             * Format: int64
             * @description Keys tombstoned by a full refresh.
             */
            tombstone_count: number;
            /**
             * Format: int64
             * @description Rows matching the key's current content.
             */
            unchanged_count: number;
            /**
             * Format: int64
             * @description Screening (E9b): delivered records with no active score reaching `review_low` — genuinely new as far as the model can tell.
             */
            unmatched_count?: number | null;
            /**
             * Format: date-time
             * @description Run-logical last-write time. Receipts were written once until E9b; the screening pass now updates the row after the match stage, because the verdicts do not exist until the run has scored.
             */
            updated_at: string;
        };
        /** @description One retained metric snapshot, with the rates derived from it. */
        InsightPoint: {
            /** Format: int64 */
            auto_merge_pairs: number;
            /** @description chrono's display form (`YYYY-MM-DD HH:MM:SS[.f] UTC`). */
            captured_at: string;
            /** Format: int64 */
            duplicate_groups: number;
            /**
             * Format: double
             * @description Duplicate records over records; null for an empty corpus.
             */
            duplicate_rate?: number | null;
            /** Format: int64 */
            duplicate_records: number;
            /** Format: int64 */
            entities: number;
            /** Format: int64 */
            largest_group: number;
            /** Format: int64 */
            records: number;
            /**
             * Format: double
             * @description Records over entities; null when there are none.
             */
            records_per_entity?: number | null;
            /** Format: int64 */
            review_backlog: number;
            /** Format: int64 */
            review_band_pairs: number;
            run_id: string;
        };
        /** @description `GET …/insights`: the retained metric series, newest first. */
        InsightSeries: {
            series: components["schemas"]["InsightPoint"][];
            /** Format: int64 */
            snapshot: number;
        };
        /** @description A unit of work on the dispatcher's queue: its kind, params, lifecycle state and retry bookkeeping. */
        Job: {
            /**
             * Format: int64
             * @description Attempts made so far.
             */
            attempt: number;
            /**
             * Format: int64
             * @description Incremented by every clear; fences readiness verdicts composed before the clear. Read as COALESCE(clear_number, 0).
             */
            clear_number?: number | null;
            /**
             * Format: date-time
             * @description When the job was enqueued.
             */
            created_at: string;
            /** @description Principal that created the job. */
            created_by?: string | null;
            /** @description The dataset this job runs against. NULL only for org-level kinds (provision) — every lake-touching job carries it, and the per-dataset writer lock keys on it once the queue is re-scoped. */
            dataset_id?: string | null;
            /** @description Why the job failed, as a class the UI can act on: precondition (an input is missing — expected during onboarding), transient_io (worth retrying), config (the tenant config is wrong), internal (a bug). Null until a failure. */
            error_class?: string | null;
            /** @description The failure's human text, already chain-flattened. Kept beside error_class so a steward sees the reason without reading pod logs. */
            error_detail?: string | null;
            /**
             * Format: date-time
             * @description When the job finished.
             */
            finished_at?: string | null;
            /** @description The job's unique id (UUIDv7, minted at enqueue). */
            id: string;
            /** @description Optional dedup key, unique per org. */
            idempotency_key?: string | null;
            /** @description Image digest the planning dispatcher ran, so a deploy mid-run is legible. */
            image_digest?: string | null;
            /** @description The job kind (run_all, correct, maintain, train, ...). */
            kind: string;
            /**
             * Format: int64
             * @description Vestigial: no statement consults it. It bounded the job-level retry that went with the legacy in-process arm (#645); the live budget is task_instances.max_tries, per attempt.
             */
            max_attempts: number;
            /**
             * Format: date-time
             * @description Earliest time the job may be claimed. A retry sets it to the backoff deadline.
             */
            not_before?: string | null;
            /** @description The tenant this job runs for. */
            org_id: string;
            /** @description The dispatcher process epoch that planned or adopted the run. */
            owner_epoch?: string | null;
            /** @description Kind-specific parameters. */
            params: unknown;
            /** @description sha256 over the compiled DAG's per-node policy (retries, backoff, timeout, class, segment); a divergence proceeds with the diff logged. */
            policy_hash?: string | null;
            /**
             * Format: int64
             * @description Claim priority; higher runs first.
             */
            priority: number;
            /** @description Requested runner resource class. */
            resource_class?: string | null;
            /** @description The run this job produced, once dispatched. */
            run_id?: string | null;
            /** @description The schedule that enqueued the job, if any. */
            schedule_id?: string | null;
            /**
             * Format: date-time
             * @description When the job started running.
             */
            started_at?: string | null;
            /** @description Lifecycle state (queued, dispatching, running, succeeded, failed, canceling, canceled). */
            state: string;
            /** @description sha256 over the compiled DAG's shape (names, versions, edges, trigger rules), written at planning. The task rows are the accepted topology for readiness and settlement; a new plan or clear still refuses to mix fingerprints (batch-orchestration-design §3.4). */
            structural_fingerprint?: string | null;
            /** @description Propagated trace context. */
            trace_context?: string | null;
            /**
             * Format: date-time
             * @description When the job row was last updated.
             */
            updated_at: string;
        };
        /** @description One dataset's jobs, newest first: the body of `GET …/jobs`. */
        JobList: {
            jobs: components["schemas"]["Job"][];
        };
        /**
         * @description `POST /v1/orgs/{org}/api-keys`: the new key. `key` is the plaintext, shown
         *     exactly once; only its hash is stored.
         */
        KeyIssued: {
            id: string;
            key: string;
            role: string;
        };
        /** @description `DELETE /v1/orgs/{org}/api-keys/{key_id}`: whether a live key was revoked. */
        KeyRevoked: {
            revoked: boolean;
        };
        /** @description The gray band a labelling page was drawn from. */
        LabelBand: {
            /** Format: double */
            max: number;
            /** Format: double */
            min: number;
        };
        /** @description How much labelled signal a tenant has, split by verdict and origin. */
        LabelCoverage: {
            by_origin: components["schemas"]["LabelOrigins"];
            matches: number;
            non_matches: number;
            total: number;
        };
        /** @description A model version scored against the tenant's own labels. */
        LabelEvaluation: {
            /** @description Per label origin that has any evaluable label. */
            by_origin: {
                [key: string]: components["schemas"]["ConfusionMetrics"];
            };
            counts: components["schemas"]["EvaluationCounts"];
            curve: components["schemas"]["CurvePoint"][];
            model_version_label: string;
            overall: components["schemas"]["ConfusionMetrics"];
            /** Format: double */
            threshold: number;
        };
        /** @description `GET …/labels`: the recorded labels, newest first. */
        LabelList: {
            labels: components["schemas"]["PairLabel"][];
        };
        /** @description How many labels a tenant has, by origin. */
        LabelOrigins: {
            human: number;
            llm: number;
            reviewer: number;
        };
        /** @description `GET …/labeling/next`: the next uncertain pairs and the coverage so far. */
        LabelingQueue: {
            band: components["schemas"]["LabelBand"];
            coverage: components["schemas"]["LabelCoverage"];
            items: components["schemas"]["UncertainPair"][];
            /** Format: int64 */
            snapshot: number;
            /**
             * Format: double
             * @description The `auto_merge` threshold the pairs are ordered around.
             */
            threshold: number;
        };
        /** @description A blocking key whose block is large enough to dominate a run. */
        LargestBlockEstimate: {
            key_values: string[];
            /**
             * Format: int64
             * @description Which rule this block belongs to, since every rule is now broken down
             *     rather than only the first.
             */
            match_key: number;
            /**
             * Format: int64
             * @description The pairs a run SCORES in this block, under this model's link type.
             */
            pairs: number;
            /**
             * Format: int64
             * @description Rows carrying this key value. Reported beside the pairs because the two
             *     answer different questions — how much work, and how lopsided the data —
             *     and because `pairs` is quadratic in `rows`, which is the whole reason one
             *     value can dominate a run.
             */
            rows: number;
        };
        /** @description A destination's most recent delivery, summarised over its result kinds. */
        LastDelivery: {
            /** @description When the journal last changed for this run. */
            at: string;
            /**
             * @description The kinds not delivered, each with why: `access`, `transient`,
             *     `conflict`, `precondition` or `internal`.
             */
            failed: components["schemas"]["DeliveryFailureSummary"][];
            /** @description The run delivered. */
            run_id: string;
            /** @description The kinds delivered. */
            sent: string[];
            /**
             * @description `sent` when every kind reached the destination, `failed` when any did
             *     not, `queued` while a delivery job is on its way.
             */
            state: string;
        };
        /** @description A page of Lead conversion proposals. */
        LeadConversionPage: {
            items: components["schemas"]["LeadConversionView"][];
            /** @description Pass as `cursor` for the next page; null on the last. */
            next_cursor?: string | null;
        };
        /** @description A proposed Lead conversion. */
        LeadConversionView: {
            /** @description The Account the Lead converted into. */
            account_id?: string | null;
            apply_detail?: string | null;
            /**
             * @description The apply, once begun: `applying`, `converted`, `converted_externally`,
             *     `failed` or `skipped_stale`.
             */
            apply_status?: string | null;
            connection_id: string;
            /** @description The Contact it converts into. */
            contact_external_id: string;
            contact_record_key: string;
            /** @description RFC 3339. */
            created_at: string;
            decided_by?: string | null;
            entity_id: string;
            /** @description Name it to approve or reject. */
            fingerprint: string;
            id: string;
            /** @description The Lead's Salesforce id and record key. */
            lead_external_id: string;
            lead_record_key: string;
            /** @description `planned`, `approved`, `rejected` or `superseded`. */
            status: string;
        };
        /** @description `GET …/lexicon`: the dataset's nickname pairs. */
        Lexicon: {
            pairs: components["schemas"]["LexiconPair"][];
        };
        /**
         * @description One nickname equivalence: either variant standardizes to the other. The
         *     same shape in both directions (`PUT` body and responses).
         */
        LexiconPair: {
            variant_a: string;
            variant_b: string;
        };
        /** @description `PUT …/lexicon`: the saved pairs and the full rebuild they queued. */
        LexiconSaved: {
            /** @description The `run_all_full` job that re-standardizes with the new pairs. */
            apply_job: string;
            pairs: components["schemas"]["LexiconPair"][];
        };
        /** @description Which member supplied one golden attribute, and by which survivorship rule. */
        LineageItem: {
            attribute: string;
            record_key: string;
            rule: string;
            source_record_id: string;
            source_system: string;
        };
        /** @description `GET …/match-preview`: what the active model would do to the current lake. */
        MatchPreviewView: {
            sample: components["schemas"]["PreviewPairView"][];
            total: number;
            would_auto_merge: number;
            would_review: number;
        };
        /** @description A page of active pairwise match scores, at a pinned snapshot. */
        MatchScoresPage: {
            items: components["schemas"]["ScoredPair"][];
            /** @description Pass as `cursor` for the next page; null on the last page. */
            next_cursor?: string | null;
            /**
             * Format: int64
             * @description The lake snapshot every page of this walk reads; the cursor pins it.
             */
            snapshot: number;
        };
        /** @description An immutable version of a tenant's matching model: the settings document the engine scores against, its hash, provenance and activation state. */
        MatchingModel: {
            /**
             * Format: date-time
             * @description When this version was activated, if it ever was.
             */
            activated_at?: string | null;
            /**
             * Format: date-time
             * @description When the version was created.
             */
            created_at: string;
            /** @description Principal that created the version. */
            created_by: string;
            /** @description The dataset whose corpus this model was trained for. */
            dataset_id: string;
            /** @enum {string} */
            entity_type: "person" | "account";
            /** @description The version row's unique id (UUIDv7, minted when the version is created). */
            id: string;
            /** @description SHA-256 of model_json, so a scored row can be tied back to the exact document that produced it. */
            model_hash: string;
            /** @description The settings document the engine loads (comparison levels, their SQL, m/u probabilities, blocking rules). Stored as text, not jsonb, so it round-trips byte-exact — model_hash is taken over these bytes and the engine's determinism depends on them. */
            model_json: string;
            /** @description The identity stamped onto every row this model scores (match_scores.model_version, runs.model_version). It is NOT the version number: it must equal the model_version the frozen term-frequency snapshot CSV is keyed by, because the TF lookup joins on (model_version, tf_snapshot_id) and a mismatch silently returns no term frequencies — changing a pair's score rather than failing. Seeded from the org's ER_MODEL_VERSION; required when uploading a model, for the same reason. */
            model_version_label: string;
            /** @description The model's name within the tenant; versions are monotonic within a name, so one tenant can keep several models (a classic rule model beside a trained one) and switch between them. */
            name: string;
            /** @description The tenant this model version belongs to. */
            org_id: string;
            /** @description Where this version came from: the seeded starter file, a training run (corpus digest, args, seed), an authored upload, or the version it was derived from. */
            provenance: unknown;
            /** @enum {string} */
            state: "draft" | "active" | "archived";
            /** @description The frozen term-frequency snapshot this model scores against, when it has one. Paired with model_version_label by the TF lookup. */
            tf_snapshot_id?: string | null;
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
            /**
             * Format: int64
             * @description The monotonic version number within (org, name). Versions are immutable: a retrain or a weight override mints the next one rather than editing this.
             */
            version: number;
        };
        /** @description An apply's outcome. */
        MergeApplyView: {
            /** @description Why it settled as it did. */
            detail?: string | null;
            /** @description `applying`, `applied`, `failed`, `skipped_stale` or `applied_externally`. */
            status: string;
        };
        /**
         * @description One entity's merge plan (`GET …/merge-plans`): its elected master, the
         *     golden preview, every member as `source_system:source_record_id`, and the
         *     same group confidence the duplicates view shows.
         */
        MergePlan: {
            /** @description The surviving company name for an account. */
            company_name?: string | null;
            /** @description The surviving web domain for an account. */
            domain?: string | null;
            email?: string | null;
            entity_id: string;
            family_name?: string | null;
            given_name?: string | null;
            /**
             * Format: int64
             * @description Null when the group has no within-group scored edge.
             */
            group_confidence?: number | null;
            master_key?: string | null;
            master_record_key?: string | null;
            member_confidences: {
                [key: string]: number;
            };
            /** Format: int64 */
            member_count?: number | null;
            member_records: string[];
            phone_e164?: string | null;
        };
        /** @description `GET …/merge-plans` (JSON form). */
        MergePlanList: {
            /** @description The dataset's result type, `person` or `account`. */
            entity_type: string;
            items: components["schemas"]["MergePlan"][];
        };
        MergePreview: {
            pair: [
                string,
                string
            ];
            source: components["schemas"]["GoldenRow"];
            source_members: string[];
            target: components["schemas"]["GoldenRow"];
            target_count: number;
            version: string;
        };
        /** @description A merge preview in full: what approving it would do. */
        MergePreviewDetail: {
            apply?: components["schemas"]["MergeApplyView"] | null;
            decided_by?: string | null;
            decision_reason?: string | null;
            /** @description Provider field → `{before, after}` on the master. */
            field_changes: unknown;
            history: components["schemas"]["MergePreviewEvent"][];
            /**
             * @description The members' synchronized preimages, the master and the policy inputs
             *     (the persisted proposal).
             */
            proposal: unknown;
            /**
             * @description Related-record counts per member; null while `related_counts_state` is
             *     `unavailable`.
             */
            related_counts?: unknown;
            related_counts_state: string;
            summary: components["schemas"]["MergePreviewSummary"];
        };
        /** @description One state change in a preview's history. */
        MergePreviewEvent: {
            actor: string;
            /** @description RFC 3339. */
            at: string;
            fingerprint: string;
            from_status?: string | null;
            to_status: string;
        };
        /** @description A page of merge previews. */
        MergePreviewPage: {
            items: components["schemas"]["MergePreviewSummary"][];
            /** @description Pass as `cursor` for the next page; null on the last. */
            next_cursor?: string | null;
        };
        /** @description One merge preview, without its member snapshots. */
        MergePreviewSummary: {
            connection_id: string;
            /** @description RFC 3339. */
            created_at: string;
            /**
             * @description Who decided it — a principal, or `policy:<rule id>` for an
             *     auto-approval.
             */
            decided_by?: string | null;
            entity_id: string;
            /** @description Name it to approve or reject. */
            fingerprint: string;
            id: string;
            /** Format: int64 */
            lake_snapshot: number;
            master_record_key: string;
            /** Format: int64 */
            member_count: number;
            object: string;
            /** @description The writeback policy revision it was built under. */
            policy_revision: string;
            /**
             * Format: double
             * @description Match evidence: for each victim, its strongest scored edge to another
             *     member, then the weakest of those. Null when absent.
             */
            score?: number | null;
            /** @description `planned`, `approved`, `rejected` or `superseded`. */
            status: string;
        };
        /** @description One compensation step of an undo. */
        MergeRestoreStepView: {
            /** @description `never_assert`, `undelete`, `recreate` or `revert_master`. */
            kind: string;
            /** @description For `recreate`: the new Salesforce id of the recreated record. */
            new_id?: string | null;
            outcome?: string | null;
            /** @description `in_flight`, `done` or `failed`. */
            status: string;
            /** @description The Salesforce id acted on (the record key for `never_assert`). */
            target_id: string;
        };
        /** @description The undo of an applied merge. */
        MergeRestoreView: {
            /** @description What was refused rather than overwritten. */
            conflicts: Record<string, never>[];
            detail?: string | null;
            /** @description The job working on it, when this request queued one. */
            job_id?: string | null;
            /** @description Always false: records the merge reparented to the master stay there. */
            related_records_reverted: boolean;
            /** @description `restoring`, `restored`, `partial` or `failed`. */
            status: string;
            steps: components["schemas"]["MergeRestoreStepView"][];
        };
        /** @description `POST …/merge-previews/apply`: the job that will apply approved previews. */
        MergesApplying: {
            job_id: string;
            state: string;
        };
        /** @description One run's resolution metrics, kept so the dashboard can show a TREND rather than only a current value. The dashboard has always computed its numbers live from the lake, which means it can say what is true now and nothing about whether that is better or worse than last week — which is the question an operator actually has. */
        MetricSnapshot: {
            /**
             * Format: int64
             * @description Active scores at or above the auto-merge threshold.
             */
            auto_merge_pairs: number;
            /**
             * Format: date-time
             * @description The run's logical clock, not wall time — so a replayed fixture produces the same snapshot.
             */
            captured_at: string;
            /**
             * Format: date-time
             * @description Run-logical creation time.
             */
            created_at: string;
            /**
             * Format: int64
             * @description Entities with more than one member.
             */
            duplicate_groups: number;
            /**
             * Format: int64
             * @description Records sitting in an entity with more than one member — the numerator of the duplicate rate. Counting GROUPS instead would call a 5-record cluster and a 2-record cluster the same amount of duplication.
             */
            duplicate_records: number;
            /**
             * Format: int64
             * @description Entities the run resolved them into.
             */
            entities: number;
            /** @description Content-derived row id: sha256('metric_snapshots:' || run_id). */
            id: string;
            /**
             * Format: int64
             * @description Members in the biggest entity. A sudden jump here is the signature of an over-merge, which an average cluster size hides completely.
             */
            largest_group: number;
            /**
             * Format: int64
             * @description Records in the standardized corpus.
             */
            records: number;
            /**
             * Format: int64
             * @description Open review items after the run — the work the thresholds are handing to humans.
             */
            review_backlog: number;
            /**
             * Format: int64
             * @description Active scores in the gray band: scored, not merged. The two together say where the thresholds are actually sitting.
             */
            review_band_pairs: number;
            /** @description The run these metrics describe. One snapshot per run, so a re-run of the same id overwrites rather than double-counting. */
            run_id: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time.
             */
            updated_at: string;
        };
        /** @description One run's duplicate attribution, per source system. The corpus-wide duplicate rate says a tenant has a problem; it does not say WHERE the problem comes from, and the answer is nearly always one feed. Retained per run beside metric_snapshots for the same reason that table exists: a live number says what is true now and nothing about whether a source is getting better or worse. */
        MetricSnapshotSource: {
            /**
             * Format: date-time
             * @description The run's logical timestamp, duplicated here so the series is readable without joining.
             */
            captured_at: string;
            /**
             * Format: int64
             * @description How many duplicate groups contain at least one of this source's records. A source can account for few duplicate RECORDS while touching many groups, which is the signature of a feed that adds one bad row to everything rather than one bad batch.
             */
            contributed_groups: number;
            /**
             * Format: date-time
             * @description Creation stamp (the run's logical timestamp).
             */
            created_at: string;
            /**
             * Format: int64
             * @description How many of them share an entity with at least one other record — counted by RECORD rather than by group, the same judgement metric_snapshots made: counting groups calls a five-record cluster and a pair the same amount of duplication.
             */
            duplicate_records: number;
            /** @description Content-derived row id: sha256('metric_snapshot_sources:' || run_id || ':' || source_system). */
            id: string;
            /**
             * Format: int64
             * @description How many of this source's records are in the corpus.
             */
            records: number;
            /** @description The run this attribution describes; shares its id with the metric_snapshots row. */
            run_id: string;
            /** @description The delivering source system. */
            source_system: string;
            /**
             * Format: date-time
             * @description Last-update stamp; a re-run of the same run_id corrects rather than appends.
             */
            updated_at: string;
        };
        /** @description `GET …/metrics`: the dashboard counters, snapshot-pinned. */
        Metrics: {
            /** Format: int64 */
            duplicate_groups: number;
            /** Format: int64 */
            entities: number;
            /** Format: int64 */
            open_reviews: number;
            /** Format: int64 */
            records: number;
            /** Format: int64 */
            records_in_duplicate_groups: number;
            /** Format: int64 */
            snapshot: number;
        };
        /** @description `POST …/models/compile`: the compiled version and what the compiler decided. */
        ModelCompiled: components["schemas"]["ModelSummary"] & {
            notes: string[];
        };
        /**
         * @description `GET …/models/{name}/versions/{version}`: the version with its document and
         *     per-field weights.
         */
        ModelDetail: components["schemas"]["ModelSummary"] & {
            /** @description The stored settings document, as text. */
            model_json: string;
            /**
             * @description Per comparison level: m/u and the log-odds they imply. Null when the
             *     document does not parse.
             */
            weights: unknown;
        };
        /** @description `GET …/models/{name}/versions/{version}/evaluation`. */
        ModelEvaluation: components["schemas"]["LabelEvaluation"] & {
            name: string;
            state: string;
            /** Format: int64 */
            version: number;
        };
        /**
         * @description The model registry's wire projection. `model_json` is omitted from list
         *     responses — it is the largest field by far and a list of twenty versions
         *     would be mostly settings documents nobody asked for.
         *     One model version in the registry, without its settings document.
         */
        ModelSummary: {
            /** @description RFC 3339, microseconds. */
            activated_at?: string | null;
            /**
             * Format: int32
             * @description The comparator algorithm the document was trained with; null when the
             *     stored document does not parse.
             */
            comparator_algorithm_version?: number | null;
            /** @description RFC 3339, microseconds. */
            created_at: string;
            created_by: string;
            entity_type: string;
            id: string;
            model_hash: string;
            model_version_label: string;
            name: string;
            provenance: unknown;
            state: string;
            tf_snapshot_id?: string | null;
            /** Format: int64 */
            version: number;
        };
        /** @description A tenant: its config pointer, lake env, lifecycle state and active config version. */
        Org: {
            /**
             * Format: int64
             * @description The currently published config version, if any.
             */
            active_config_version?: number | null;
            /** @description Path to the tenant's config document. */
            config_path: string;
            /**
             * Format: date-time
             * @description When the tenant was created.
             */
            created_at: string;
            /** @description Optional object-store root for tenant purge. */
            drop_root?: string | null;
            /** @description Lake connection env (catalog, data path, metadata schema). */
            env: unknown;
            /** @description The tenant's unique id (UUIDv7, minted at creation). */
            id: string;
            /**
             * Format: int64
             * @description How many of this org's jobs may be active at once, across its datasets (the noisy-neighbor cap). NULL inherits the server default (ER_ORG_JOB_CAP, which ships as 1 — the pre-dataset single-writer profile). The per-DATASET writer lock is separate and absolute.
             */
            max_concurrent_jobs?: number | null;
            /** @description The tenant's unique name (the routing handle; URLs stay name-based). */
            name: string;
            /** @enum {string|null} */
            plan?: "free" | null;
            /**
             * Format: int64
             * @description The org's record allowance: the most connected records (standardized source records, summed over its datasets) it may hold before new deliveries are refused with 402. NULL is unlimited. The commercial unit is connected records (#518); the operator sets it per pilot.
             */
            record_allowance?: number | null;
            /** @description Bucket the auto-ingest poller watches for this tenant. Null means auto-ingest is off, which is every existing tenant — the feature has to be opted into, because a poller that starts reading a bucket nobody pointed at it would be ingesting data on its own initiative. */
            s3_ingest_bucket?: string | null;
            /** @description Key prefix under `s3_ingest_bucket`, with one directory per config source beneath it. A column rather than a key in `env` deliberately: `env` is handed to the engine subprocess, while this is read by the control plane itself, and D5 is what happens when the two stores of per-tenant settings disagree. */
            s3_ingest_prefix?: string | null;
            /** @enum {string} */
            state: "provisioning" | "active" | "suspended" | "purging";
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
        };
        /**
         * @description `POST /v1/orgs` replayed for an org whose provisioning already finished:
         *     the org as it is (#1732). Nothing was written, so no admin key is minted.
         *     The first call's key was the one-time key, and a lost one is replaced by
         *     issuing a new key, not by re-provisioning.
         */
        OrgAlreadyProvisioned: {
            /**
             * Format: int64
             * @description The default dataset's active config version.
             */
            config_version?: number | null;
            /** @description The provision job that finished the org, when it was auto-provisioned. */
            job_id?: string | null;
            name: string;
            state: string;
            tenant?: string | null;
        };
        /** @description An org registered without auto-provisioning: the other body of `POST /v1/orgs`. */
        OrgCreated: {
            name: string;
            /** @description What seeding the starter model did: `seeded` plus a reason or the version. */
            starter_model: unknown;
        };
        /** @description One org in the operator's registry: an item of `GET /v1/orgs`. */
        OrgItem: {
            /** Format: int64 */
            active_config_version?: number | null;
            created_at: string;
            id: string;
            name: string;
            state: string;
        };
        /**
         * @description An org being provisioned, with the admin key shown once: the body of
         *     `POST /v1/orgs` when auto-provisioning is on (#864 batch 2). Each
         *     struct below declares its fields in the order of the `json!` literal it
         *     replaced, which is the order the envelope ledger records.
         */
        OrgProvisioned: {
            admin_key: string;
            admin_key_id: string;
            /** Format: int64 */
            config_version: number;
            job_id: string;
            name: string;
            state: string;
            tenant?: string | null;
        };
        /** @description The DuckDB knobs an org's env sets, each `null` when unset. */
        OrgResources: {
            duckdb_memory_limit?: string | null;
            /** Format: int64 */
            duckdb_threads?: number | null;
        };
        /** @description `GET /v1/orgs/{org}/usage`: the org's consumption of its allowance. */
        OrgUsage: {
            /**
             * Format: int64
             * @description The allowance; null is unlimited.
             */
            allowance?: number | null;
            /** @description True once `records >= limit`: new deliveries are refused with 402. */
            at_limit: boolean;
            datasets: components["schemas"]["DatasetUsage"][];
            /**
             * Format: int64
             * @description Sample records (#1787) left out of `records`: what the org's sample
             *     datasets hold, up to `SAMPLE_RECORDS`. Zero without a sample.
             */
            exempt: number;
            /**
             * Format: int64
             * @description Where new deliveries start to be refused: the allowance plus its
             *     soft buffer (`ALLOWANCE_BUFFER_PERCENT`), or the allowance itself on
             *     the free plan. Null when unlimited.
             */
            limit?: number | null;
            /**
             * @description True once `records > allowance`: the org is inside its soft buffer.
             *     Deliveries are still accepted until `limit`; this is the moment to
             *     raise the allowance, not a refusal (#1522). The free plan has no
             *     buffer, so there it is never true without `at_limit`.
             */
            over_allowance: boolean;
            /**
             * @description The org's plan: `free` (#1619), or null for an operator-set
             *     allowance or none.
             */
            plan?: string | null;
            /** Format: int64 */
            records: number;
            /**
             * Format: int64
             * @description `allowance - records`, never negative; null when unlimited.
             */
            remaining?: number | null;
            /**
             * @description Always `records`: connected records, summed over every dataset, less
             *     `exempt`.
             */
            unit: string;
        };
        /** @description An org's detail: the body of `GET /v1/orgs/{org}`. */
        OrgView: {
            /** Format: int64 */
            active_config_version?: number | null;
            drop_root?: string | null;
            id: string;
            name: string;
            resources: components["schemas"]["OrgResources"];
            state: string;
        };
        /** @description A human (or model) verdict on one candidate pair — the training signal the engine has always been able to learn from and never had. One row per (dataset, pair) — record keys are lake-local — and a re-label corrects the previous verdict rather than stacking another. */
        PairLabel: {
            /**
             * Format: date-time
             * @description When the verdict was first recorded.
             */
            created_at: string;
            /** @description The dataset whose record pair this verdict is about — record keys are lake-local. */
            dataset_id: string;
            /** @description UUIDv7, minted by the application. */
            id: string;
            /** @description The actor that recorded the verdict. */
            labeled_by: string;
            /** @description The model whose score prompted this label, when there was one. Null for a label recorded without a score in front of it. */
            model_version?: string | null;
            /** @description Optional free text from the labeller. */
            note?: string | null;
            /** @description The tenant whose corpus the pair belongs to; every read is scoped by it. */
            org_id: string;
            /** @enum {string} */
            origin: "human" | "reviewer" | "llm";
            /** @description The pair's lower record key, canonical order — the same ordering match_scores uses, so a label and a score describe the same pair. */
            rec_a_key: string;
            /** @description The pair's higher record key, canonical order. */
            rec_b_key: string;
            /**
             * Format: double
             * @description The match probability shown to the labeller, so a later accuracy pass can tell what the model thought at the time rather than what it thinks now.
             */
            score_at_label?: number | null;
            /**
             * Format: date-time
             * @description When it was last corrected.
             */
            updated_at: string;
            /** @enum {string} */
            verdict: "match" | "no_match";
        };
        /**
         * @description One duplicate group in a **person** dataset: an entity with two or more
         *     member records, its evidence metadata, and a golden preview (#1234).
         */
        PersonDuplicateGroup: {
            /** @description The golden record's email, when assembled. */
            email?: string | null;
            /** @description The resolved entity. */
            entity_id: string;
            /** @description The golden record's family name, when assembled. */
            family_name?: string | null;
            /** @description The golden record's given name, when assembled. */
            given_name?: string | null;
            /**
             * Format: int64
             * @description The group's confidence (0–100), or null when no member edge is scored.
             */
            group_confidence?: number | null;
            /** @description The strongest-attached member, or null when the group is unscored. */
            master_record_key?: string | null;
            /** @description The comparison fields any within-group edge matched on. */
            matched_fields: string[];
            /** @description Each scored member's attachment confidence (0–100), by member key. */
            member_confidences: {
                [key: string]: number;
            };
            /**
             * Format: int64
             * @description How many source records resolved to it.
             */
            member_count: number;
            /** @description The member records, as `<source_system>:<source_record_id>`, ordered. */
            members: string[];
            /** @description The model versions whose scores link the group, deduplicated. */
            model_versions: string[];
            /** @description Whether a steward asserted or verified the group. */
            verified: boolean;
        };
        /** @description A page of a person dataset's duplicate groups, at a pinned snapshot. */
        PersonDuplicatesPage: {
            items: components["schemas"]["PersonDuplicateGroup"][];
            /** @description Pass as `cursor` for the next page; null on the last page. */
            next_cursor?: string | null;
            /**
             * Format: int64
             * @description The lake snapshot every page of this walk reads; the cursor pins it.
             */
            snapshot: number;
        };
        /** @description A person entity's golden record, as of the pinned snapshot. */
        PersonGolden: {
            addr_city?: string | null;
            addr_number?: string | null;
            addr_postal?: string | null;
            addr_region?: string | null;
            addr_street?: string | null;
            addr_unit?: string | null;
            /** Format: date */
            birth_date?: string | null;
            email?: string | null;
            family_name?: string | null;
            given_name?: string | null;
            id: string;
            metadata?: unknown;
            phone_e164?: string | null;
            survivorship_version: string;
        };
        /** @description One sampled pair from a match preview. */
        PreviewPairView: {
            /**
             * Format: int64
             * @description The display integer of `match_probability`.
             */
            confidence: number;
            /** @description The comparison evidence; null if it was not valid JSON. */
            evidence: unknown;
            /** Format: double */
            match_probability: number;
            rec_a_key: string;
            rec_b_key: string;
        };
        /** @description `POST …/merge-previews/generate`: the job that will build previews. */
        PreviewsGenerating: {
            job_id: string;
            state: string;
        };
        /** @description `GET …/profile`: the latest profile, or that there is none yet. */
        Profile: components["schemas"]["ProfileReport"] | components["schemas"]["ProfileNotYet"];
        /** @description One coded observation a profile made about a corpus — a column mostly null, a blocking key dominated by one value, a record id that is not unique. Stored rather than derived at read time because the thresholds that produced a finding belong to the run that applied them: re-deriving later against changed thresholds would silently rewrite history, and a finding is the part of a profile a user is most likely to act on. */
        ProfileFinding: {
            /** @description The finding's registry code (P001, P002, …). Codes are append-only and a retired rule keeps its code, so a stored finding stays interpretable after the rule that made it is gone — which is the point of coding them rather than storing only prose. */
            code: string;
            /** @description The column the finding is about, or the empty string for a dataset-level finding (a duplicate row rate, a schema change). A sentinel rather than NULL because this column is in the natural key, and a NULL key column never matches in a MERGE's ON clause — every re-profile would insert a second copy of the same finding. */
            column_name: string;
            /**
             * Format: date-time
             * @description Run-logical creation time.
             */
            created_at: string;
            /** @description The measurements behind the message — the shares, counts and thresholds — so a consumer can chart or re-check a finding without re-reading the column profile. NULL for a finding whose message is already complete. */
            detail?: unknown;
            /** @description Content-derived row id: sha256('profile_findings:' || profile_run_id || ':' || code || ':' || column_name). */
            id: string;
            /** @description The finding in one human sentence, with its numbers already in it. Rendered rather than templated at read time because the numbers are what make it actionable, and a message assembled later could be assembled against different data than the one that triggered it. */
            message: string;
            /** @description The profile run that produced this finding. Named for the relation it points at, per the foreign-key convention; no `references` is declared because DuckLake enforces no foreign keys (V11). */
            profile_run_id: string;
            /** @description How much the finding should interrupt: `error`, `warning` or `info`. Carried on the row rather than looked up from the registry so that a severity reclassification does not retroactively change what a past profile reported. */
            severity: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time.
             */
            updated_at: string;
        };
        /** @description Nothing has profiled this subject and tier yet. */
        ProfileNotYet: {
            /** @description Always false. */
            profiled: boolean;
            subject: string;
            /** Format: int64 */
            tier: number;
        };
        /** @description The latest profile of one corpus stage. */
        ProfileReport: {
            /** @description Empty for a tier-1 run, which does not measure keys. */
            candidate_keys: components["schemas"]["CandidateKeyItem"][];
            /** Format: date-time */
            captured_at: string;
            /** Format: int64 */
            column_count: number;
            /**
             * @description One generated column-profile row per column. Value-bearing fields
             *     (top values, examples) are redacted below Steward.
             */
            columns: unknown[];
            config_hash?: string | null;
            corpus_digest: string;
            /** Format: int64 */
            data_snapshot: number;
            /** Format: int64 */
            duration_ms: number;
            findings: components["schemas"]["ProfileFinding"][];
            ingest_batch_id?: string | null;
            model_version?: string | null;
            profile_run_id: string;
            /** @description Always true. */
            profiled: boolean;
            /** Format: int64 */
            row_count: number;
            /** Format: double */
            sample_proportion?: number | null;
            /** Format: int64 */
            sample_seed?: number | null;
            /**
             * @description Whether the figures come from a sample (then `sample_proportion` says
             *     how much of the corpus it covered).
             */
            sampled: boolean;
            source_system: string;
            subject: string;
            /** Format: int64 */
            tier: number;
        };
        /** @description One execution of the dataset profiler over one corpus stage, and the cache key for its result. A profile exists to be looked at repeatedly and compared against the previous delivery, so recomputing it on every view would make the cheap tier expensive for no new information. */
        ProfileRun: {
            /**
             * Format: date-time
             * @description The run's logical clock, not wall time — so a replayed fixture produces the same row.
             */
            captured_at: string;
            /**
             * Format: int64
             * @description Columns profiled. Read with row_count it says how wide the scan was, which is the only honest predictor of what a re-profile will cost.
             */
            column_count: number;
            /** @description The config version in force when the profile ran, so a finding about a blocking rule can be traced to the rule set it was judged against. NULL for a profile that predates any published config — the common case for a first delivery, which is exactly when profiling is most useful. */
            config_hash?: string | null;
            /** @description A content digest of the rows profiled, and the actual cache key: one hash per row over all its columns, summed (so row order does not matter) and folded together with the row count. Equal digest means equal data, which is the question a cache has to answer — unlike the lake snapshot, which also moves when something unrelated is written, including this profile itself. Computed in one extra scan, which is cheap beside the distinct counts and top-k the profile already pays for. */
            corpus_digest: string;
            /**
             * Format: date-time
             * @description Run-logical creation time.
             */
            created_at: string;
            /**
             * Format: int64
             * @description Wall-clock cost of the profile, kept so the decision to run a deeper tier can be made from a measurement rather than a guess.
             */
            duration_ms: number;
            /** @description Content-derived row id: sha256('profile_runs:' || subject || ':' || source_system || ':' || corpus_digest || ':' || tier). */
            id: string;
            /** @description For a `raw` subject profiled automatically as a delivery lands, the delivery it describes — which lets drift be read between two consecutive batches. Provenance and ONLY provenance: this described itself as the per-delivery cache key until the auto-profile was built, and it was neither, because the key is `corpus_digest` and nothing populated this column at all. The digest is the better key anyway — two deliveries carrying identical content share it, where keying on the batch recomputes the same answer for every redelivery of an unchanged file. NULL for the standardized and golden subjects, which describe the whole corpus rather than one landing, and NULL for a profile an operator or a schedule asked for, which describes whatever is landed now rather than one batch. */
            ingest_batch_id?: string | null;
            /** @description The model whose rules a tier-2 or tier-3 profile measured, when one existed. NULL is the normal case for a new corpus and is not a defect: the candidate-key estimates are deliberately computable without a model. */
            model_version?: string | null;
            /**
             * Format: int64
             * @description Rows the profile actually read, which is the sampled count when sampling was on. Named row_count rather than rows because `rows` is reserved in DuckDB and a column called that cannot be selected unquoted.
             */
            row_count: number;
            /**
             * Format: double
             * @description The sampled share of rows, NULL when the whole corpus was read.
             */
            sample_proportion?: number | null;
            /**
             * Format: int64
             * @description The salt the deterministic sample was drawn with, NULL when unsampled. Recorded because the sample is reproducible only if the seed is known, and a profile nobody can redraw cannot be compared against its successor.
             */
            sample_seed?: number | null;
            /** @description Whether the figures come from a sample. Stored as its own flag rather than inferred from sample_proportion, because a consumer rendering a number has to know whether it is exact before it decides how to label it. */
            sampled: boolean;
            /**
             * Format: int64
             * @description The DuckLake snapshot version the profile was computed against — informational provenance, deliberately NOT the cache key. It cannot be: the snapshot counter is per-catalog and this profile's own write advances it, so keying on it means every profile invalidates itself and the stored result grows a duplicate on every view instead of being reused. Found by the e2e test that asserts two profiles of unchanged data are one row.
             */
            snapshot: number;
            /** @description The source whose delivered rows were profiled, or `*` when the subject is not source-scoped. A sentinel rather than NULL because this column is part of the natural key, and NULL never equals NULL in a MERGE's ON clause — a nullable key column would miss every match and insert a duplicate profile on each run. */
            source_system: string;
            /** @description Which stage of the corpus was profiled: `raw` (as delivered, per source), `standardized` (the canonical attributes), or `golden` (post-resolution). The same aggregates run over all three, which is why a post-resolution profile costs no new machinery. Not an accepted_values list because DuckLake enforces no CHECK constraints (V11) and declaring one would promise a guarantee no layer provides. */
            subject: string;
            /**
             * Format: int64
             * @description Profiling depth: 1 shape (one aggregate pass), 2 entity-resolution readiness (blocking cost, skew, coverage), 3 model readiness (agreement rates, u-probability pre-flight). Kept in the key so a cheap profile is never mistaken for a deep one, and so asking for tier 3 does not read a tier 1 row and report it as complete.
             */
            tier: number;
            /**
             * Format: date-time
             * @description Run-logical last-write time. A re-profile of an unchanged snapshot rewrites the row in place rather than appending, so this moves while the rest of the row does not.
             */
            updated_at: string;
        };
        /** @description `GET …/quality`: the report, or the unconfigured answer. */
        Quality: components["schemas"]["QualityReport"] | components["schemas"]["QualityUnconfigured"];
        /** @description The record-quality score distribution, by band. */
        QualityBuckets: {
            /** Format: int64 */
            at_least_80: number;
            /** Format: int64 */
            below_50: number;
            /** Format: int64 */
            between_50_80: number;
        };
        /** @description The mean of each quality dimension; null when nothing is scored. */
        QualityDimensions: {
            /** Format: double */
            completeness?: number | null;
            /** Format: double */
            freshness?: number | null;
            /** Format: double */
            validity?: number | null;
        };
        /** @description A configured dataset's record-quality report. */
        QualityReport: {
            buckets: components["schemas"]["QualityBuckets"];
            /** @description Always true. */
            configured: boolean;
            dimensions: components["schemas"]["QualityDimensions"];
            /** Format: double */
            max_score?: number | null;
            /** Format: double */
            mean_score?: number | null;
            /** Format: double */
            min_score?: number | null;
            /** Format: int64 */
            scored: number;
            worst: components["schemas"]["WorstRecord"][];
        };
        /** @description A dataset with no quality rules configured: nothing has been scored. */
        QualityUnconfigured: {
            /** @description Always false. */
            configured: boolean;
            /**
             * Format: int64
             * @description Always 0.
             */
            scored: number;
        };
        /** @description A per-record data-quality score, 0-100, with the three dimensions kept separately. The dimensions are kept because a single number says a record is bad and not what to do about it: complete-but-invalid, valid-but-empty and simply old are three different jobs. */
        RecordQuality: {
            /**
             * Format: double
             * @description Weighted fraction of the configured attributes that are populated.
             */
            completeness: number;
            /**
             * Format: date-time
             * @description Run-logical creation time.
             */
            created_at: string;
            /**
             * Format: double
             * @description 1.0 within `fresh_days` of the run, decaying to 0.0 at `stale_days`. NULL when the source carries no timestamp, because unknown age is not the same as old.
             */
            freshness?: number | null;
            /** @description Content-derived row id: sha256('record_qualities:' || record_key). */
            id: string;
            /** @description The standardized record scored. */
            record_key: string;
            /** @description The run that scored it. */
            run_id: string;
            /**
             * Format: double
             * @description 0-100, the weighted mean of the dimensions that APPLY to this record. A dimension that cannot be judged is left out of the mean rather than counted as zero.
             */
            score: number;
            /**
             * Format: date-time
             * @description That run's logical clock.
             */
            scored_at: string;
            /**
             * Format: date-time
             * @description Run-logical last-write time.
             */
            updated_at: string;
            /**
             * Format: double
             * @description Fraction of the PRESENT validatable fields that passed standardization. NULL when the record has none of them — a record with no email is already penalised by completeness, and scoring its validity zero would penalise the same absence twice.
             */
            validity?: number | null;
        };
        /** @description `GET …/records?key=…`: the standardized records found, snapshot-pinned. */
        RecordsByKey: {
            /**
             * @description One object per found record: `record_key` plus the dataset entity
             *     type's standardized columns, so the keys depend on that type.
             */
            items: unknown[];
            /** Format: int64 */
            snapshot: number;
        };
        /** @description One candidate entity for an unsaved record. */
        ResolveCandidate: {
            /**
             * @description Which band the score falls in under the org's thresholds:
             *     `auto_merge` / `review` / `reject`.
             */
            band: string;
            /**
             * Format: int64
             * @description The score as the product shows it: the 1–100 projection's display
             *     integer (`dedupe_core::confidence`), so a caller rendering this never
             *     maps the probability itself.
             */
            confidence: number;
            /**
             * @description The entity that record currently belongs to, when it belongs to one. A
             *     record that has never been through reconcile has no entity yet, and
             *     saying `null` is more honest than inventing one.
             */
            entity_id?: string | null;
            /**
             * @description Per-comparison evidence behind the score (the waterfall the review queue shows), keyed by each comparison's
             *     output column `<c>`: `gamma_<c>` is the comparison level the pair
             *     reached, `mw_<c>` that level's match weight (log2 Bayes factor),
             *     `mw_tf_adj_<c>` the term-frequency adjustment (only on comparisons with
             *     term frequencies), and `match_weight` the pair's total. The prefixes are
             *     a fixed contract: a model declaring others is refused at upload.
             */
            evidence: unknown;
            /** Format: double */
            match_probability: number;
            /** @description The record the payload matched. */
            record_key: string;
        };
        /** @description What resolving an unsaved record returned. */
        ResolveResult: {
            candidates: components["schemas"]["ResolveCandidate"][];
            /**
             * @description The single value a form or an ingestion pipeline branches on: the best
             *     candidate's band (`auto_merge` / `review`), `reject` when there are none,
             *     or `ambiguous` when candidates in two or more different entities each
             *     clear `auto_merge` — the record would merge into either, so no one
             *     entity is the answer and a person should decide.
             */
            decision: string;
            /**
             * Format: int64
             * @description The lake snapshot the corpus was read at, so a caller can tell whether it
             *     resolved against fresh data.
             */
            snapshot: number;
        };
        /** @description A fresh planning job accepted for a resume: the body of `POST …/jobs/{job_id}/resume`. */
        ResumeAccepted: {
            job_id: string;
            state: string;
        };
        /**
         * @description One review-queue item: the stored row plus the shipped `confidence`.
         *
         *     Spelled out rather than flattened from the generated `PageRow`/`ByIdRow`:
         *     those names repeat in every entity's `read` module, so registering them
         *     would collide, and the `From` impls destructure each row exhaustively, so a
         *     column added to the statement fails to compile here instead of silently
         *     leaving the wire.
         */
        ReviewItem: {
            /**
             * Format: int64
             * @description The display integer of `match_probability`; absent when it is null.
             */
            confidence?: number | null;
            entity_id?: string | null;
            first_seen_run_id: string;
            id: string;
            last_seen_run_id: string;
            /**
             * Format: double
             * @description Null for a structural escalation, which is not a scored pair.
             */
            match_probability?: number | null;
            reason: string;
            rec_a_key?: string | null;
            rec_b_key?: string | null;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            resolved_at?: string | null;
            resolved_by?: string | null;
            status: string;
            /** @description `pair` for a record-pair review, `entity` for an entity-subject one. */
            subject_type: string;
            waterfall?: unknown;
        };
        /** @description `GET …/reviews/{review_id}/merge-group`: the union of both sides' entities. */
        ReviewMergeGroup: {
            /**
             * @description Records-by-key items (each record's values, keyed by the dataset's
             *     entity type), each stamped with the `entity_id` it belongs to.
             */
            items: unknown[];
            /** Format: int64 */
            snapshot: number;
            /** @description The union's size before the key cap truncated `items`. */
            total: number;
        };
        /** @description `GET …/reviews`: one keyset page of the review queue. */
        ReviewPage: {
            items: components["schemas"]["ReviewItem"][];
            next_cursor?: string | null;
            /** Format: int64 */
            snapshot: number;
            /**
             * Format: int64
             * @description Open unscored escalations a probability band hid (0 with no band).
             */
            unscored_hidden: number;
        };
        /** @description One entity event a run emitted. */
        RunEventItem: {
            details?: unknown;
            entity_id: string;
            event_type: string;
            id: string;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            occurred_at: string;
            run_id: string;
            /**
             * Format: int64
             * @description The run-local order; the page cursor.
             */
            seq: number;
        };
        /** @description `GET …/runs/{run_id}/entity-events`: one keyset page of a run's events. */
        RunEventPage: {
            items: components["schemas"]["RunEventItem"][];
            next_cursor?: string | null;
            run_id: string;
            /** Format: int64 */
            snapshot: number;
        };
        /** @description One pipeline run in the run ledger, newest first. */
        RunItem: {
            /**
             * Format: int64
             * @description Pairs this run scored at or above the auto-merge threshold. Absent
             *     when the dataset has no readable config, so no count is reported
             *     against the wrong threshold.
             */
            auto_merged_pairs?: number | null;
            config_hash: string;
            ended_at?: string | null;
            id: string;
            /** @description `full`, `incremental`, `correct`, … */
            mode: string;
            model_version?: string | null;
            rebuild_reason?: string | null;
            /**
             * Format: int64
             * @description The lake snapshot holding this run's results: pass it as `snapshot` to
             *     a result read to read THIS run's output after a newer run has moved
             *     the lake. Null while the run is unfinished, and for runs finished
             *     before #1229, which never recorded one.
             */
            snapshot?: number | null;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            started_at: string;
            status: string;
            tf_snapshot_id?: string | null;
        };
        /** @description What the auto-ingest poller has already read, one row per (dataset, source). The poller runs on every dispatcher tick and the newest object under a prefix stays the newest until a new one arrives, so without this row the same CSV would be re-ingested every few seconds forever — an unbounded run loop over the tenant's own lake. An upsert rather than a log: the question it answers is 'what is already in', not 'what has ever been in', and the audit log already answers the second. */
        S3IngestCursor: {
            /**
             * Format: date-time
             * @description When this source was first auto-ingested.
             */
            created_at: string;
            /** @description The source binding this cursor polls for (#1606); NULL only for a cursor written before bindings, which the next binding-driven poll adopts. */
            dataset_binding_id?: string | null;
            /** @description The dataset the polled source lands in. */
            dataset_id: string;
            /** @description The delivery this object became, tying the cursor to the audit row and the run it enqueued. */
            delivery_id: string;
            /** @description The object's ETag when it was read. The reason this column exists: a tenant who overwrites `crm/daily.csv` with new content leaves the key identical, so a key-only cursor would never read the new rows. Nullable because a listing can omit it. */
            etag?: string | null;
            /** @description UUIDv7, minted by the application. */
            id: string;
            /** @description The full S3 key of the object last ingested, kept whole so a tenant asking 'which file produced this run' gets the answer rather than a reconstruction. */
            object_key: string;
            /** @description The tenant whose prefix was polled; every read is scoped by it. */
            org_id: string;
            /**
             * Format: int64
             * @description The object's size at ingest, so a later shrink is visible as one.
             */
            size_bytes: number;
            /** @description The config source this object landed as — the first path segment under the tenant's prefix. */
            source: string;
            /**
             * Format: date-time
             * @description When it was last auto-ingested.
             */
            updated_at: string;
        };
        /**
         * @description One Salesforce connection, without its credentials: the answer to the
         *     Salesforce registration body this route took before connections were
         *     generic, kept exactly so a client written against it sees no change.
         */
        SalesforceConnectionItem: {
            active: boolean;
            api_version: string;
            auth_kind: string;
            id: string;
            instance_url: string;
            name: string;
        };
        /** @description A recurring job schedule for a tenant: its kind, cron and source. */
        Schedule: {
            /**
             * Format: date-time
             * @description When the schedule was created.
             */
            created_at: string;
            /** @description The cron expression. */
            cron: string;
            /** @description The dataset this schedule enqueues for. */
            dataset_id: string;
            /** @description Whether the schedule is active. */
            enabled: boolean;
            /** @description The schedule's unique id. */
            id: string;
            /** @description The job kind the schedule enqueues. */
            kind: string;
            /**
             * Format: date-time
             * @description When the schedule last enqueued a job.
             */
            last_enqueued_at?: string | null;
            /** @description The tenant this schedule runs for. */
            org_id: string;
            /** @description Kind-specific parameters. */
            params: unknown;
            /** @description What created the schedule (api, config:correction_pass, system:lake_maintain). */
            source: string;
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
        };
        /** @description `POST …/schedules`: the schedule just created. */
        ScheduleCreated: {
            cron: string;
            id: string;
            kind: string;
        };
        /** @description One dataset schedule. */
        ScheduleItem: {
            cron: string;
            enabled: boolean;
            id: string;
            /** @description The job kind it enqueues. */
            kind: string;
            last_enqueued_at?: string | null;
            /**
             * @description What each job this schedule enqueues runs with: for a Salesforce pull
             *     (`extract`) the connection, object, source and mode; for a `profile`
             *     its subject. Limited to the keys the kind's job reads, so a key nothing
             *     reads is never echoed back. Never a credential: a pull names its
             *     connection by `connection_id`, and the connection's secret stays on the
             *     connection.
             */
            params: Record<string, never>;
            /** @description `api` or `config`: a config-owned schedule is changed by publishing. */
            source: string;
        };
        /** @description `PATCH …/schedules/{schedule_id}`: the schedule's new enabled state. */
        ScheduleToggled: {
            enabled: boolean;
            id: string;
        };
        /**
         * @description One active pairwise score (`GET …/match-scores`): the pair, its probability
         *     and evidence, and the shipped `confidence` (#1234). The same columns as an
         *     [`UncertainPair`], read by a different statement.
         */
        ScoredPair: {
            /** Format: int64 */
            confidence: number;
            /**
             * @description Per-comparison evidence behind the score, keyed by each comparison's
             *     output column `<c>`: `gamma_<c>` is the comparison level the pair
             *     reached, `mw_<c>` that level's match weight (log2 Bayes factor),
             *     `mw_tf_adj_<c>` the term-frequency adjustment (only on comparisons with
             *     term frequencies), and `match_weight` the pair's total. The prefixes are
             *     a fixed contract: a model declaring others is refused at upload.
             */
            evidence: unknown;
            /** Format: double */
            match_probability: number;
            model_version: string;
            rec_a_key: string;
            rec_b_key: string;
            run_id: string;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            scored_at: string;
        };
        /** @description An accepted activation and the live status of its training, rebuild and import. */
        SourceActivationReceipt: {
            /** Format: int64 */
            config_version: number;
            delivery_id: string;
            id: string;
            rebuild_job_id?: string | null;
            rebuild_state?: string | null;
            /** @description Set once the sample job has a pipeline run. */
            run_id?: string | null;
            sample_job_id: string;
            sample_state: string;
            source: string;
            train_job_id?: string | null;
            train_state?: string | null;
        };
        /** @description Ordered source attribute and original header used on both sides of the mapping workflow. */
        SourceColumnMapping: {
            attribute: string;
            column: string;
        };
        /** @description A CSV source edit against the active configuration the customer reviewed. */
        SourceDraftIn: {
            /**
             * Format: int64
             * @description Version active when this source was edited.
             */
            base_version: number;
            date_format: string;
            /** @description Canonical attribute and input header in ingest declaration order. */
            mappings: components["schemas"]["SourceColumnMapping"][];
            name: string;
            /** Format: int64 */
            priority_rank: number;
            record_id_column: string;
            updated_at_column: string;
        };
        /**
         * @description One source checked against its dataset's grain (`config/validate`, #1612).
         *
         *     The codes are the profile-findings registry's (P013–P017), the same ones a
         *     raw profile of the source stores, so a finding seen at validation and the
         *     one on the source's profile are the same rule saying the same thing.
         */
        SourceFinding: {
            /** @description True when the finding makes the document invalid: publish refuses it. */
            blocking: boolean;
            /** @description The registry code, e.g. `P013`. */
            code: string;
            /** @description The delivered column, or the attribute, it is about. */
            column_name: string;
            /**
             * @description The measurements behind the message: counts and column names, never
             *     a delivered value.
             */
            detail: unknown;
            /** @description One sentence carrying its numbers and its remedy. */
            message: string;
            /** @description `error`, `warning` or `info`. */
            severity: string;
            /** @description The config source it is about. */
            source: string;
        };
        /** @description One source's share of a run's duplication. */
        SourceInsight: {
            /** @description chrono's display form (`YYYY-MM-DD HH:MM:SS[.f] UTC`). */
            captured_at: string;
            /** Format: int64 */
            contributed_groups: number;
            /**
             * Format: double
             * @description Null when the source contributed no records.
             */
            duplicate_rate?: number | null;
            /** Format: int64 */
            duplicate_records: number;
            /** Format: int64 */
            records: number;
            run_id: string;
            source_system: string;
        };
        /** @description `GET …/insights/sources`: each source's share of one run's duplication. */
        SourceInsights: {
            /** @description The run reported on; null (with no sources) before any run retained one. */
            run_id?: string | null;
            /** Format: int64 */
            snapshot: number;
            sources: components["schemas"]["SourceInsight"][];
        };
        /** @description Suggested source configuration. A missing choice needs manual input. */
        SourceMappingProposal: {
            entity_type: string;
            /** @description Suggested mappings in declaration order. Ingest hashes source values in this order. */
            mappings: components["schemas"]["SourceColumnMapping"][];
            record_id_column?: string | null;
            updated_at_column?: string | null;
        };
        /** @description One staged steward correction: recorded, not yet applied to the lake. */
        Staged: {
            action_id: string;
            /** @description Always false: the correction lands on the next apply, not the next run. */
            pending_until_next_reconcile: boolean;
            /** @description Always `staged`. */
            status: string;
        };
        /** @description One staged correction handed to an `apply_corrections` job (`apply_now`). */
        StagedApplied: {
            action_id: string;
            apply_job: string;
            /** @description Always false. */
            pending_until_next_reconcile: boolean;
            /** @description Always `staged`: the job, not this request, applies it. */
            status: string;
        };
        /** @description Several staged corrections, waiting for an apply. */
        StagedBatch: {
            action_ids: string[];
            /** @description Always `staged`. */
            status: string;
        };
        /**
         * @description Several staged corrections handed to an `apply_corrections` job
         *     (`apply_now`). Still `staged`: the job, not this request, applies them.
         */
        StagedBatchApplied: {
            action_ids: string[];
            apply_job: string;
            /** @description Always `staged`. */
            status: string;
        };
        /** @description `GET …/staged`: how many steward actions await the next reconcile. */
        StagedCount: {
            /** Format: int64 */
            pending_count: number;
        };
        /**
         * @description The staged-action response envelope (`_steward_action`): always `staged`
         *     here, so `pending_until_next_reconcile` is false (immediate apply is the
         *     infra-bound writer-lock path).
         *     The staged response for a call that staged SEVERAL actions (O6).
         *
         *     A sibling of [`staged_response`] rather than a widening of it: three other
         *     handlers stage exactly one action, and their response shape is read by the
         *     frontend and pinned by tests. `action_id` is carried for the callers that
         *     predate the list — it is the first of `action_ids`, which is the whole
         *     truth.
         *     Per-record steward actions, staged and waiting for an apply.
         */
        StagedRecords: {
            /** @description The first of `action_ids`: the single-record callers' handle. */
            action_id?: string | null;
            action_ids: string[];
            /** @description How many records the call named. */
            count: number;
            /** @description Always false: the actions land on the next apply. */
            pending_until_next_reconcile: boolean;
            /** @description Always `staged`. */
            status: string;
        };
        /** @description Per-record steward actions handed to ONE `apply_corrections` job. */
        StagedRecordsApplied: {
            action_id?: string | null;
            action_ids: string[];
            apply_job: string;
            count: number;
            pending_until_next_reconcile: boolean;
            /** @description Always `staged`: the job, not this request, applies them. */
            status: string;
        };
        /** @description A steward action staged for review/apply: its payload, state and outcome. */
        StagedStewardAction: {
            /** @description The action payload. */
            action: unknown;
            /**
             * Format: date-time
             * @description When the action was applied, if it has been.
             */
            applied_at?: string | null;
            /**
             * Format: date-time
             * @description When the action was staged.
             */
            created_at: string;
            /** @description Principal that staged the action. */
            created_by: string;
            /** @description The dataset whose lake this action drains into. */
            dataset_id: string;
            /** @description The failure reason, if the action failed. */
            error?: string | null;
            /** @description The staged action's unique id. */
            id: string;
            /** @description The tenant the action applies to. */
            org_id: string;
            /** @enum {string} */
            state: "pending" | "applied" | "failed";
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
        };
        /**
         * @description `POST …/survivorship/preview`: what a draft's golden-record rules would do
         *     to real golden records (#1616).
         */
        SurvivorshipPreview: {
            /**
             * Format: int64
             * @description Of those, the entities whose golden record changes.
             */
            changed_entities: number;
            /**
             * Format: int64
             * @description Golden fields that change across the sample.
             */
            changed_fields: number;
            entities: components["schemas"]["SurvivorshipPreviewEntity"][];
            /**
             * Format: int64
             * @description Entities assembled.
             */
            sampled: number;
            /**
             * Format: int64
             * @description The lake snapshot both assemblies read.
             */
            snapshot: number;
        };
        /** @description One previewed entity. */
        SurvivorshipPreviewEntity: {
            /** @description Whether any of its golden values changes. */
            changed: boolean;
            /** @description The resolved entity. */
            entity_id: string;
            fields: components["schemas"]["SurvivorshipPreviewField"][];
            /**
             * Format: int64
             * @description The member records the rules chose among.
             */
            members: number;
        };
        /**
         * @description One golden field of one previewed entity, under the active config and the
         *     draft.
         */
        SurvivorshipPreviewField: {
            /**
             * @description The survivorship token that decides it under the draft (`address`
             *     decides every address column at once).
             */
            attribute: string;
            /** @description Whether the golden value changes. */
            changed: boolean;
            /** @description The golden-record column. */
            column: string;
            /**
             * @description The rule that decided the active value (`tiebreak_deterministic` when
             *     every rule tied).
             */
            current_rule?: string | null;
            /** @description The source system of the member record that supplied the active value. */
            current_source?: string | null;
            /** @description The golden value under the active config. */
            current_value?: string | null;
            /** @description The rule that would decide the draft's. */
            proposed_rule?: string | null;
            /** @description The source system of the member record that would supply the draft's. */
            proposed_source?: string | null;
            /** @description The golden value under the draft. */
            proposed_value?: string | null;
        };
        /** @description A tenant's own label for entities and review groups: the vocabulary a steward sorts work by. */
        Tag: {
            /** @description Whether the tag is in use. Retiring is a soft delete: `taggings` references this row, every foreign key in this schema is NO ACTION, and a hard DELETE would therefore fail for exactly the tags that had been used — which is the bug D11 found in webhooks. Keeping the row also keeps the history legible: what a group was once marked as is part of why it was handled the way it was. */
            active: boolean;
            /** @enum {string|null} */
            apply_min_role?: "steward" | "admin" | null;
            /**
             * Format: date-time
             * @description When the tag was created.
             */
            created_at: string;
            /** @description The actor that created the tag. */
            created_by: string;
            /** @description What the tag means, for the steward who inherits it. Null when nobody wrote one. */
            description?: string | null;
            /** @description The tag's unique id (UUIDv7, minted by the application). */
            id: string;
            /** @enum {string} */
            kind: "user" | "system";
            /** @description The label a steward sees and types. Unique per tenant among active tags, because two tags with one name make a filter ambiguous and a bulk action unsafe. */
            name: string;
            /** @description The tenant that owns the tag. A tag is never shared across tenants: it names one tenant's own workflow. */
            org_id: string;
            /**
             * Format: date-time
             * @description Wall-clock last-write time.
             */
            updated_at: string;
        };
        /** @description `POST …/tags/{tag_id}/apply`: always `true` (a missing tag is a 404). */
        TagApplied: {
            applied: boolean;
        };
        /** @description `GET /v1/orgs/{org}/tags`: the org's tags (or those on one subject). */
        TagList: {
            tags: components["schemas"]["Tag"][];
        };
        /** @description `POST …/tags/{tag_id}/unapply`: always `true` (an absent tagging is a 404). */
        TagRemoved: {
            removed: boolean;
        };
        /** @description `DELETE /v1/orgs/{org}/tags/{tag_id}`: always `true` (unknown is a 404). */
        TagRetired: {
            retired: boolean;
        };
        /** @description `GET …/tags/{tag_id}/subjects`: what one tag is applied to. */
        TagSubjects: {
            subjects: components["schemas"]["Tagging"][];
        };
        /** @description One tag applied to one subject: the attachment, kept apart from the tag so retiring a tag does not rewrite what it was applied to. */
        Tagging: {
            /**
             * Format: date-time
             * @description When the tag was applied.
             */
            created_at: string;
            /** @description The actor that applied the tag. Kept because tagging is how work is assigned, so who claimed it matters. */
            created_by: string;
            /** @description The dataset whose subject this tag is applied to — subject ids are lake-local. */
            dataset_id: string;
            /** @description The tagging's unique id (UUIDv7, minted by the application). */
            id: string;
            /** @description The tenant. Denormalised from the tag so every read is scoped by one predicate rather than a join — the same reason every other tenant-scoped relation carries it. */
            org_id: string;
            /** @description The entity id or review id. Deliberately NOT a foreign key: an entity lives in the lake and a review is rebuilt by every reconcile, so a database-level reference would be to a row this store does not own. A tagging whose subject has gone is harmless — it reads as absent and is cleaned up by nothing, which is the honest cost of tagging something another store owns. */
            subject_id: string;
            /** @description What was tagged: `entity` (a resolved cluster, by its entity id) or `review` (an open review item). Two kinds rather than two tables, because a filter and a bulk action want one list of 'things tagged X' and a union of two relations would make every such read a join. */
            subject_type: string;
            /** @description The tag applied. */
            tag_id: string;
            /**
             * Format: date-time
             * @description Wall-clock last-write time.
             */
            updated_at: string;
        };
        /** @description `GET …/taggings`: every tagging in a dataset, capped. */
        TaggingList: {
            taggings: components["schemas"]["Tagging"][];
            /** @description True when the cap cut the list: the caller has not seen every tagging. */
            truncated: boolean;
        };
        /** @description One try of one task of one job (Airflow's task_instance shape): the live try has live = TRUE, archived tries have live NULL and stay in the table as history (batch-orchestration-design §4.2). */
        TaskInstance: {
            /** @enum {string|null} */
            archived_reason?: "retry" | "cleared" | "restarted" | null;
            /** @description Progress counters, replaced on every heartbeat and at finish. */
            counters?: unknown;
            /**
             * Format: date-time
             * @description Row created.
             */
            created_at: string;
            /** @description Copied from the job at planning (NULL for org-level jobs); the per-dataset pod lock keys on it once the executor is re-scoped. */
            dataset_id?: string | null;
            /** @enum {string|null} */
            error_class?: "transient_io" | "lock_conflict" | "precondition" | "config" | "contradiction" | "non_convergence" | "data" | "internal" | "infrastructure" | "resources" | "timeout" | null;
            /** @description Why this try failed, as the API reports it: the chain-flattened error (errfmt::chain), truncated to 2000 chars. Read it from GET …/jobs/{job_id}/tasks; raw pod logs are not served (they can carry record values). */
            error_detail?: string | null;
            /** @enum {string|null} */
            escalated_from?: "S" | "M" | null;
            /**
             * Format: int64
             * @description Container exit code: the pod's own on finish, the watch's observation on record_evidence. Evidence for the row, never a classifier input (§6.5).
             */
            exit_code?: number | null;
            /**
             * Format: date-time
             * @description Terminal state recorded.
             */
            finished_at?: string | null;
            /**
             * Format: date-time
             * @description Last heartbeat.
             */
            heartbeat_at?: string | null;
            /** @description er_ids::natural_id('task_instances', [job_id, task_id, try_number]): a pure function of the attempt key, so the Job name is one too. */
            id: string;
            /** @description Image digest this try ran, so a deploy mid-run is legible. */
            image_digest?: string | null;
            /** @description The work order: pinned upstream references, the RunPlan, params. Written whole by mark_scheduled at every readiness verdict (never merged), by advance_segment for a fused member, and copied by the retry insert; NULL on a none row. */
            input?: unknown;
            /** @description The run (jobs.id == run_id). */
            job_id: string;
            /** @description batch/v1 Job name, `er-t-{20 hex of id}-l{launches}`, of the Job that ran this try; for a fused non-head member, the segment head's Job (advance_segment copies it). */
            k8s_job_name?: string | null;
            /** @enum {string} */
            kind: "pod" | "control";
            /**
             * Format: int64
             * @description Infrastructure budget consumed by this try: Job creates whose pod never ran user code, plus disruptions while running; 1 for a member advanced inside a running segment pod.
             */
            launches: number;
            /** @description TRUE on the live try, NULL once archived (NULLs are distinct, so the partial unique index admits one live row per coordinate). */
            live?: boolean | null;
            /**
             * Format: int64
             * @description Infrastructure budget per try.
             */
            max_launches: number;
            /**
             * Format: int64
             * @description Cumulative try budget (Airflow max_tries): retries at planning; previous_try_number + retries after a clear. Eligible to retry while try_number <= max_tries.
             */
            max_tries: number;
            /** @enum {string|null} */
            next_resource_class?: "S" | "M" | "L" | null;
            /** @description Node the pod landed on. */
            node_name?: string | null;
            /**
             * Format: date-time
             * @description Backoff deadline for up_for_retry; a short capacity wait for scheduled.
             */
            not_before?: string | null;
            /** @description Tenant. */
            org_id: string;
            /** @enum {string|null} */
            outcome?: "done" | "no_op" | null;
            /** @description The serialized DurableOutput (a LakeRef or Plan), written at finish. */
            output?: unknown;
            /** @description The dispatcher process epoch (UUIDv7 minted at start) that claimed the launch; adoption rewrites it. */
            owner_epoch?: string | null;
            /** @description Pod that ran this try, from the pod's bound token on first contact; cross-checked by the watch. */
            pod_name?: string | null;
            /** @description Pod UID, recorded from the token's claim; the watch confirms it. */
            pod_uid?: string | null;
            /**
             * Format: date-time
             * @description Launch claimed (write-ahead, before the create).
             */
            queued_at?: string | null;
            /** @enum {string|null} */
            resource_class?: "S" | "M" | "L" | null;
            /**
             * Format: date-time
             * @description Readiness fired.
             */
            scheduled_at?: string | null;
            /** @description Fusion segment id resolved at planning; NULL for a task that runs alone. */
            segment?: string | null;
            /**
             * Format: int64
             * @description Topological position from assembly; display and claim order.
             */
            seq: number;
            /**
             * Format: int64
             * @description Lake snapshot of the task's last commit: the durable reference downstream pins to.
             */
            snapshot_end?: number | null;
            /**
             * Format: int64
             * @description Lake snapshot before the task's first commit.
             */
            snapshot_start?: number | null;
            /**
             * Format: date-time
             * @description Pod reported start.
             */
            started_at?: string | null;
            /** @enum {string} */
            state: "none" | "scheduled" | "queued" | "running" | "up_for_retry" | "restarting" | "canceling" | "succeeded" | "skipped" | "failed" | "timed_out" | "upstream_failed" | "upstream_skipped" | "canceled";
            /** @description Task::NAME, stable across renames. */
            task_id: string;
            /** @description Claimable while the job is canceling (finish). */
            teardown: boolean;
            /** @description Platform evidence, distinct from error_class, free text: OOMKilled, Evicted, DeadlineExceeded, Unschedulable, no_pod_created, vanished, quota, sigterm, sigkill, fenced, stale_start, structural_mismatch, build_skew, control_plane_unreachable, no_terminal_record, heartbeat_timeout, dispatcher_restart, revoked, and kin. */
            termination_reason?: string | null;
            /** @description traceparent of this try's span, a child of jobs.trace_context. */
            trace_context?: string | null;
            /** @enum {string} */
            trigger_rule: "all_succeeded" | "all_terminal" | "any_failed";
            /**
             * Format: int64
             * @description 1-based try. A new row per try.
             */
            try_number: number;
            /**
             * Format: date-time
             * @description Row updated.
             */
            updated_at: string;
            /** @description Upstream task_ids in input-pin order. Readiness and compose_input use these persisted edges, not the dispatcher's current compiled graph. */
            upstream: unknown;
        };
        /** @description Every try of every task of one job: the body of `GET …/jobs/{job_id}/tasks`. */
        TaskList: {
            tasks: components["schemas"]["TaskInstance"][];
        };
        /**
         * @description `POST …/transforms/preview`: a draft's cleanse rules over real raw values,
         *     rule by rule (#1615).
         */
        TransformPreview: {
            attribute: string;
            /** @description The delivered column the attribute is mapped from. */
            column: string;
            /**
             * Format: int64
             * @description Distinct raw values among them; `values` holds at most the sample.
             */
            distinct_values: number;
            /**
             * Format: int64
             * @description Live records of the source considered.
             */
            records: number;
            /** @description The draft's rules for the attribute, in order, as configured. */
            rules: unknown[];
            /**
             * Format: int64
             * @description The lake snapshot sampled.
             */
            snapshot: number;
            source: string;
            values: components["schemas"]["TransformPreviewValue"][];
        };
        /** @description One standardized column of a previewed value. */
        TransformPreviewColumn: {
            /** @description The standardized column (`phone_e164`, `addr_street`, …). */
            column: string;
            /** @description Its value as the standardize stage computes it from the final value. */
            value?: string | null;
        };
        /** @description One distinct raw value and what the draft's rules make of it. */
        TransformPreviewValue: {
            /**
             * @description One of those records' source id: the row the standardized columns
             *     were computed from.
             */
            example_record_id: string;
            /**
             * @description What standardization reads — the last rule's output, or the raw value
             *     when the attribute has no rules.
             */
            final_value?: string | null;
            /** @description The value as delivered; null when absent or NULL. */
            raw?: string | null;
            /**
             * Format: int64
             * @description Live records of the source carrying this raw value.
             */
            records: number;
            /** @description The attribute's standardized columns. */
            standardized: components["schemas"]["TransformPreviewColumn"][];
            /** @description Each rule's output, in rule order. */
            steps: (string | null)[];
        };
        /**
         * @description One pair the labelling session should look at next: the active score plus
         *     the shipped `confidence` (always present — every uncertain pair is scored).
         */
        UncertainPair: {
            /** Format: int64 */
            confidence: number;
            /**
             * @description Per-comparison evidence behind the score, keyed by each comparison's
             *     output column `<c>`: `gamma_<c>` is the comparison level the pair
             *     reached, `mw_<c>` that level's match weight (log2 Bayes factor),
             *     `mw_tf_adj_<c>` the term-frequency adjustment (only on comparisons with
             *     term frequencies), and `match_weight` the pair's total. The prefixes are
             *     a fixed contract: a model declaring others is refused at upload.
             */
            evidence: unknown;
            /** Format: double */
            match_probability: number;
            model_version: string;
            rec_a_key: string;
            rec_b_key: string;
            run_id: string;
            /** @description Naive lake text (`YYYY-MM-DD HH:MM:SS[.ffffff]`), not RFC 3339. */
            scored_at: string;
        };
        /** @description A record unmatch staged and handed to an `apply_corrections` job. */
        UnmatchApplied: {
            action_ids: string[];
            apply_job: string;
            entity_id: string;
            pairs: number;
            /** @description Always `applied`. */
            status: string;
        };
        /** @description A record unmatch staged as never-rules against its entity. */
        UnmatchStaged: {
            action_ids: string[];
            entity_id: string;
            pairs: number;
            /** @description Always true. */
            pending_until_next_reconcile: boolean;
            /** @description Always `staged`. */
            status: string;
        };
        /** @description An unmerge staged and handed to an `apply_corrections` job. */
        UnmergeApplied: {
            action_ids: string[];
            apply_job: string;
            pairs: number;
            /** @description Always `applied`. */
            status: string;
        };
        UnmergePreview: {
            records: string[];
            remaining: number;
            representative: string;
            /** @description Binds confirmation to the reviewed lake snapshot and member selection. */
            version?: string | null;
        };
        /** @description An unmerge staged as never-rules, waiting for the next reconcile. */
        UnmergeStaged: {
            action_ids: string[];
            /** @description How many never-rules were staged (one per peeled record). */
            pairs: number;
            /** @description Always true. */
            pending_until_next_reconcile: boolean;
            /** @description Always `staged`. */
            status: string;
        };
        /** @description An aborted upload. */
        UploadAborted: {
            state: string;
            upload_id: string;
        };
        /** @description One stored part. */
        UploadPart: {
            /** Format: int64 */
            bytes: number;
            /** Format: int64 */
            part: number;
            /** @description The part's SHA-256 as received — compare with your copy. */
            sha256: string;
        };
        /** @description An upload session: where its parts go and which have arrived. */
        UploadSession: {
            /** Format: int64 */
            bytes: number;
            /** @description RFC 3339. Past it every call but abort is a 410. */
            expires_at: string;
            /** Format: int64 */
            part_count: number;
            /**
             * Format: int64
             * @description Every part but the last is exactly this many bytes.
             */
            part_size: number;
            /** @description PUT each part's bytes here, replacing `{part}` with 1..=part_count. */
            part_url: string;
            /** @description The parts already stored, ascending: a resuming client sends the rest. */
            parts_received: number[];
            sha256: string;
            source: string;
            upload_id: string;
        };
        /** @description The upsert policies in force. */
        UpsertPolicyList: {
            items: components["schemas"]["UpsertPolicyView"][];
        };
        /** @description An upsert policy revision. */
        UpsertPolicyView: {
            connection_id: string;
            /** @description RFC 3339. */
            created_at: string;
            created_by: string;
            external_id_field: string;
            field_mapping: Record<string, never>;
            /** @description The revision an upsert preview binds. */
            id: string;
            object: string;
            sources: string[];
            writeback_allowlist: string[];
        };
        /** @description A page of upsert previews. */
        UpsertPreviewPage: {
            items: components["schemas"]["UpsertPreviewView"][];
            /** @description Pass as `cursor` for the next page; null on the last. */
            next_cursor?: string | null;
        };
        /** @description A proposed upsert. */
        UpsertPreviewView: {
            apply_detail?: string | null;
            /** @description The apply, once begun: `applying`, `created`, `updated`, `failed` or `skipped_stale`. */
            apply_status?: string | null;
            connection_id: string;
            /** @description RFC 3339. */
            created_at: string;
            decided_by?: string | null;
            entity_id: string;
            external_id_field: string;
            external_id_value: string;
            /** @description Provider field → value to write. */
            fields: Record<string, never>;
            /** @description Name it to approve or reject. */
            fingerprint: string;
            id: string;
            object: string;
            /** @description The upsert policy revision it was built under. */
            policy_revision: string;
            /** @description The Salesforce id written, once applied. */
            sf_record_id?: string | null;
            /** @description `planned`, `approved`, `rejected` or `superseded`. */
            status: string;
        };
        /** @description A tenant webhook endpoint: its URL, subscribed events and signing secret. */
        Webhook: {
            /** @description Whether the webhook is active. */
            active: boolean;
            /**
             * Format: date-time
             * @description When the webhook was registered.
             */
            created_at: string;
            /** @description Optional dataset filter: NULL subscribes to every dataset's events. */
            dataset_id?: string | null;
            /** @description The subscribed event types. */
            events: unknown;
            /** @description The webhook's unique id. */
            id: string;
            /** @description The tenant that owns the webhook. */
            org_id: string;
            /**
             * Format: date-time
             * @description Wall-clock last-write time (database default; advanced by mutations once the entity migrates).
             */
            updated_at: string;
            /** @description The delivery URL. */
            url: string;
        };
        /**
         * @description `POST /v1/orgs/{org}/webhooks`: the webhook, with its signing secret shown
         *     once.
         */
        WebhookCreated: {
            /** @description Always true. */
            active: boolean;
            /** @description The dataset this webhook is scoped to, by name; `null` is org-wide. */
            dataset?: string | null;
            events: string[];
            id: string;
            /** @description The HMAC-SHA256 key for `X-ER-Signature`; not returned again. */
            secret: string;
            url: string;
        };
        /** @description One attempt-tracked delivery of one event to one subscriber. The event is recorded here BEFORE any network call, so a subscriber that is briefly unreachable gets the event late instead of never. */
        WebhookDelivery: {
            /**
             * Format: int64
             * @description Attempts handed out. Counted when claimed, not when reported, so a drainer that dies still consumes one.
             */
            attempt: number;
            /**
             * Format: date-time
             * @description When the event was recorded, which is before any delivery was attempted.
             */
            created_at: string;
            /** @description The dataset the delivered event came from, when it has one (provenance). */
            dataset_id?: string | null;
            /**
             * Format: date-time
             * @description When a 2xx was received; NULL unless state is delivered.
             */
            delivered_at?: string | null;
            /** @description Why the last attempt did not deliver: a transport error, or the outbound-URL guard's refusal. */
            error?: string | null;
            /** @description The catalogued event (webhook::EVENT_CATALOG), e.g. job.succeeded. */
            event_type: string;
            /** @description UUIDv7, minted by the application. */
            id: string;
            /**
             * Format: int64
             * @description Attempts before giving up. Six with the backoff below spans about ten minutes.
             */
            max_attempts: number;
            /**
             * Format: date-time
             * @description When this becomes claimable. NULL means immediately; set to a backoff in the future after a retryable failure.
             */
            next_attempt_at?: string | null;
            /** @description The tenant whose subscriber this is for; every read is scoped by it. */
            org_id: string;
            /** @description The exact body to POST. Stored rather than rebuilt so a retry delivers the same bytes the signature was computed over, and so the log shows what was actually sent. */
            payload: unknown;
            /**
             * Format: int64
             * @description The subscriber's HTTP status, when the POST completed at all.
             */
            response_code?: number | null;
            /** @enum {string} */
            state: "pending" | "delivered" | "failed";
            /**
             * Format: date-time
             * @description Last write.
             */
            updated_at: string;
            /** @description The subscription being delivered to. */
            webhook_id: string;
        };
        /** @description `GET /v1/orgs/{org}/webhooks/deliveries`: recent delivery attempts. */
        WebhookDeliveryList: {
            deliveries: components["schemas"]["WebhookDelivery"][];
        };
        /** @description `GET /v1/orgs/{org}/webhooks/events`: every event a webhook can subscribe to. */
        WebhookEventCatalog: {
            events: components["schemas"]["WebhookEventItem"][];
        };
        /** @description One subscribable event. */
        WebhookEventItem: {
            description: string;
            event: string;
        };
        /** @description One active webhook, without its secret. */
        WebhookItem: {
            active: boolean;
            /**
             * @description The dataset whose events this webhook receives, by name; `null`
             *     receives every dataset's events and the org-level ones.
             */
            dataset?: string | null;
            /** @description Subscribed event names; empty subscribes to all. */
            events: unknown;
            id: string;
            url: string;
        };
        /**
         * @description `GET /v1/internal/attempts/{attempt_id}`: everything a remote attempt
         *     needs to run its task, read once at pod start.
         */
        WorkOrder: {
            /**
             * @description Salesforce credentials and watermark for an extract task, the
             *     deployment model key for an `ai_review` adjudicate task; null
             *     otherwise.
             */
            connection: unknown;
            dataset_id?: string | null;
            drop_root?: string | null;
            input?: unknown;
            job_id: string;
            kind: string;
            /** @description `(rec_a_key, rec_b_key)` verdict pairs, for a train task. */
            labels: string[][];
            /** @description The lake connection env the task opens. */
            lake_env: unknown;
            /** @description The attempt's task chain, current first. */
            lineage: string[];
            /** Format: int64 */
            max_tries: number;
            /** @description The tenant's active models, for scoring tasks. */
            models: Record<string, never>[];
            org_id: string;
            params: unknown;
            resource_class?: string | null;
            run_id: string;
            segment?: string | null;
            state: string;
            structural_fingerprint?: string | null;
            task_id: string;
            trigger_rule: string;
            /** Format: int64 */
            try_number: number;
        };
        /** @description One of the lowest-scoring records. */
        WorstRecord: {
            /** Format: double */
            completeness: number;
            /** Format: double */
            freshness?: number | null;
            record_key: string;
            /** Format: double */
            score: number;
            /** Format: double */
            validity?: number | null;
        };
        /** @description A started delegated authorization. */
        WritebackAuthorizationStarted: {
            /**
             * @description Send the reviewer here; Salesforce returns them to `redirect_uri` with
             *     `code` and `state`.
             */
            authorize_url: string;
            /** @description RFC 3339; complete before this. */
            expires_at: string;
        };
        /** @description A connection's delegated authorization, without its tokens. */
        WritebackAuthorizationView: {
            allow_automatic: boolean;
            authorized_by: string;
            /** @description RFC 3339. */
            created_at: string;
            /** @description RFC 3339. */
            revoked_at?: string | null;
            /** @description `consent_withdrawn`, `replaced` or `requested`. */
            revoked_reason?: string | null;
            scopes: string;
            sf_org_id: string;
            /** @description The Salesforce user writeback acts as. */
            sf_user_id: string;
            sf_username?: string | null;
            /** @description `active` or `revoked`. */
            status: string;
        };
        /** @description The active writeback policies of a dataset. */
        WritebackPolicyList: {
            items: components["schemas"]["WritebackPolicyView"][];
        };
        /** @description A writeback policy revision. */
        WritebackPolicyView: {
            connection_id: string;
            /** @description RFC 3339. */
            created_at: string;
            created_by: string;
            election_policy: string;
            field_mapping: unknown;
            /** @description The revision id a merge preview binds. */
            id: string;
            object: string;
            writeback_allowlist: unknown;
        };
    };
    responses: {
        /** @description The request is malformed. */
        Error400: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description No valid credential. */
        Error401: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description The org's record allowance is used up. */
        Error402: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description The credential's role is below what this operation needs. */
        Error403: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description Not found — including another org's resource, which is never distinguished from a missing one. */
        Error404: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description The request conflicts with the resource's current state. */
        Error409: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description Gone. */
        Error410: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description The body is larger than this operation accepts. */
        Error413: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description The request is well-formed but invalid; `detail` says which field and why. */
        Error422: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description Internal error. */
        Error500: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description Not available on this deployment (a store it needs is not configured). */
        Error501: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description An upstream provider failed. */
        Error502: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
        /** @description Temporarily unavailable, or not configured on this deployment. */
        Error503: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/json": {
                    detail: string;
                };
            };
        };
    };
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    get_healthz: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        status?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_merge_confirm: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    target_id: string;
                    version: string;
                };
            };
        };
        responses: {
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_merge_preview: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    target_id: string;
                };
            };
        };
        responses: {
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePreview"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_split_confirm: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    records: string[];
                    remaining: number;
                    representative: string;
                    version?: string | null;
                };
            };
        };
        responses: {
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UnmergeApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_web_orgs_by_org_datasets_by_ds_entities_by_entity_id_split_preview: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    records: string[];
                };
            };
        };
        responses: {
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UnmergePreview"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_readyz: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        ready?: unknown;
                        reason?: unknown;
                        store?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_audit: {
        parameters: {
            query?: {
                /** @description Only entries with this action. */
                action?: string;
                /** @description Only entries by this actor. */
                actor?: string;
                /** @description Keyset cursor: only entries with a smaller id; an integer. */
                before_id?: string;
                /** @description `csv` for a text/csv export; JSON otherwise. */
                format?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Only this org's entries (operator feed). */
                org?: string;
                /** @description Inclusive lower bound on the timestamp (any form `timestamptz` accepts). */
                since?: string;
                /** @description Exclusive upper bound on the timestamp. */
                until?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuditEntry"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_email: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    org?: string | null;
                    params?: {
                        [key: string]: unknown;
                    };
                    template: string;
                    to: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            422: components["responses"]["Error422"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EmailAccepted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_internal_attempts_by_attempt_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                attempt_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WorkOrder"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_attempts_by_attempt_id_finish: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                attempt_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    counters?: unknown | null;
                    error_class?: string | null;
                    error_detail?: string | null;
                    exit_code?: number | null;
                    outcome?: string | null;
                    output?: unknown | null;
                    pod_uid: string;
                    snapshot_end?: number | null;
                    snapshot_start?: number | null;
                    state: string;
                    termination_reason?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TaskInstance"] | components["schemas"]["AttemptRetried"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_attempts_by_attempt_id_heartbeat: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                attempt_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    counters?: unknown | null;
                    pod_uid: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TaskInstance"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_attempts_by_attempt_id_remote: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                attempt_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    binding_generation?: number | null;
                    commit?: boolean | null;
                    id: string;
                    namespace?: string | null;
                    op: string;
                    phase?: string | null;
                    pod_uid?: string | null;
                    request_id?: string | null;
                    session_id?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        recorded?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_internal_attempts_by_attempt_id_start: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                attempt_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    image_digest?: string | null;
                    k8s_job_name: string;
                    node_name?: string | null;
                    pod_name?: string | null;
                    pod_uid: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TaskInstance"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_jobs: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Only this org's entries (operator feed). */
                org?: string;
                /** @description Only items in this state. */
                state?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Job"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OrgItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    config_path?: string | null;
                    drop_root?: string | null;
                    entity_type?: string | null;
                    env?: {
                        [key: string]: string;
                    };
                    name: string;
                    s3_ingest_bucket?: string | null;
                    s3_ingest_prefix?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OrgAlreadyProvisioned"] | components["schemas"]["OrgProvisioned"] | components["schemas"]["OrgCreated"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OrgView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        job_id?: unknown;
                        name?: unknown;
                        purge_after?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_ai_settings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_ai_settings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    enabled: boolean;
                    model?: string | null;
                    own_key?: boolean;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_ai_usage: {
        parameters: {
            query?: {
                /** @description How far back to sum, in days: 1 to 366, default 30. */
                days?: string;
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        days?: unknown;
                        rows?: unknown;
                        since?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    patch_orgs_by_org_allowance: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    plan?: string | null;
                    record_allowance?: number | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AllowanceSet"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_api_keys: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ApiKeyList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_api_keys: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    role: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KeyIssued"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_api_keys_by_key_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                key_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["KeyRevoked"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_audit: {
        parameters: {
            query?: {
                /** @description Only entries with this action. */
                action?: string;
                /** @description Only entries by this actor. */
                actor?: string;
                /** @description Keyset cursor: only entries with a smaller id; an integer. */
                before_id?: string;
                /** @description `csv` for a text/csv export; JSON otherwise. */
                format?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Inclusive lower bound on the timestamp (any form `timestamptz` accepts). */
                since?: string;
                /** @description Exclusive upper bound on the timestamp. */
                until?: string;
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuditEntry"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_connections: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectionItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_connections: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    api_version?: string | null;
                    auth_kind?: string | null;
                    client_id?: string | null;
                    client_secret?: string | null;
                    directions?: string[] | null;
                    display_name?: string | null;
                    instance_url?: string | null;
                    name: string;
                    provider?: string | null;
                    settings?: unknown | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SalesforceConnectionItem"] | components["schemas"]["ConnectionItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_connections_aws_principal: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AwsPrincipalItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_connections_by_connection_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectionItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_connections_by_connection_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Deleted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    patch_orgs_by_org_connections_by_connection_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    directions?: string[] | null;
                    display_name?: string | null;
                    settings?: unknown | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectionItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_connections_by_connection_id_test: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConnectionTested"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_connections_by_connection_id_writeback_authorization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_connections_by_connection_id_writeback_authorization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    allow_automatic?: boolean;
                    redirect_uri: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WritebackAuthorizationStarted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_connections_by_connection_id_writeback_authorization: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_connections_by_connection_id_writeback_authorization_complete: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                connection_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    code: string;
                    state: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DatasetView"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    config_path?: string | null;
                    display_name?: string | null;
                    drop_root?: string | null;
                    entity_type?: string | null;
                    env?: {
                        [key: string]: string;
                    };
                    name: string;
                    s3_ingest_bucket?: string | null;
                    s3_ingest_prefix?: string | null;
                    sample?: boolean | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DatasetProvisioning"] | components["schemas"]["DatasetCreated"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DatasetView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_datasets_by_ds: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        job_id?: unknown;
                        name?: unknown;
                        purge_after?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    patch_orgs_by_org_datasets_by_ds: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    display_name?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DatasetView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_ai_adjudications: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        items?: unknown;
                        next_cursor?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_ai_review: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        job?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_assertions: {
        parameters: {
            query?: {
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description `true` to include retracted assertions. */
                include_retracted?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        items: unknown[];
                        next_cursor: string | null;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_assertions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    a: string;
                    apply_now?: boolean;
                    b: string;
                    kind: string;
                    note?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Staged"] | components["schemas"]["StagedApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_assertions_contradictions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ContradictionList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_datasets_by_ds_assertions_by_assertion_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                assertion_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Staged"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_bindings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BindingItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_bindings: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    cadence?: string | null;
                    connection_id: string;
                    direction: string;
                    format?: string | null;
                    path_template?: string | null;
                    read?: unknown | null;
                    result_kinds?: string[] | null;
                    source?: string | null;
                    trigger?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BindingItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_bindings_by_binding_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                binding_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BindingItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_datasets_by_ds_bindings_by_binding_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                binding_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Deleted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    patch_orgs_by_org_datasets_by_ds_bindings_by_binding_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                binding_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    cadence?: string | null;
                    format?: string | null;
                    path_template?: string | null;
                    read?: unknown | null;
                    result_kinds?: string[] | null;
                    trigger?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BindingItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_bindings_by_binding_id_deliveries: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
                binding_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_bindings_by_binding_id_deliveries: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                binding_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    run_id?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryQueued"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_blocking_estimate: {
        parameters: {
            query?: {
                /** @description How many of the largest blocks to report; an integer. */
                largest?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BlockingEstimate"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_config: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigVersionView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_config_draft: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    instruction: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigProposalOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_config_explain: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    block: string;
                    rule: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigExplainOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_config_starter: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigProposalOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_config_validate: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    yaml: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigValidation"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_config_versions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigVersionItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_config_versions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    yaml: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigDraftCreated"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_config_versions_by_version: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                version: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigVersionView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_config_versions_by_version_publish: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                version: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigPublished"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_data_quality: {
        parameters: {
            query?: {
                /** @description A record not updated in this many days counts as stale; an integer. */
                stale_days?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DataQuality"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_distributions: {
        parameters: {
            query?: {
                snapshot?: number;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_duplicates: {
        parameters: {
            query?: {
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description Read at this lake snapshot rather than the latest — a run's `snapshot`, to read that run's results after a newer run (#1229). An expired snapshot is a 410, never a read of a different one. */
                snapshot?: number;
                /** @description Exclude groups carrying this tag. */
                exclude_tag?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Only groups matched by this model version. */
                matched_by?: string;
                /** @description Only groups whose evidence names this comparison column. */
                matched_on?: string;
                /** @description Upper bound on group confidence (0–100); an integer. */
                max_confidence?: string;
                /** @description Upper bound on group size; an integer. */
                max_members?: string;
                /** @description Jump to the group containing this record key. */
                member?: string;
                /** @description Lower bound on group confidence (0–100); an integer. */
                min_confidence?: string;
                /** @description Lower bound on group size; an integer. */
                min_members?: string;
                /** @description Only groups carrying this tag. */
                tag?: string;
                /** @description `true` or `false`: only (un)verified groups. */
                verified?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PersonDuplicatesPage"] | components["schemas"]["AccountDuplicatesPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_entities_by_entity_id_links: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EntityLinkList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_entity_links: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    child_entity_id: string;
                    kind: string;
                    note?: string | null;
                    parent_entity_id: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EntityLink"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_datasets_by_ds_entity_links_by_link_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                link_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EntityLinkDeleted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_exports: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    format: string;
                    kind: string;
                    snapshot?: number | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        export_id?: unknown;
                        snapshot?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_exports_by_export_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                export_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        created_at?: unknown;
                        error_class?: unknown;
                        expires_at?: unknown;
                        export_id?: unknown;
                        finished_at?: unknown;
                        format?: unknown;
                        kind?: unknown;
                        rows?: unknown;
                        snapshot?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_exports_by_export_id_download: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                export_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            410: components["responses"]["Error410"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response: the export's artifact as an attachment, CSV, JSON Lines or Parquet as the export's `format` says. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/csv": string;
                    "application/x-ndjson": string;
                    "application/vnd.apache.parquet": string;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_extract: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": unknown;
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        job?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_golden_records: {
        parameters: {
            query?: {
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Free-text search over the golden record. */
                q?: string;
                /** @description Read at this lake snapshot rather than the latest — a run's `snapshot`, to read that run's results after a newer run (#1229). An expired snapshot is a 410, never a read of a different one. */
                snapshot?: number;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response: an Arrow IPC stream (a schema message, then record batches). Each row is one of the components named in `x-er-arrow-rows`, column for column, decided by the dataset's entity type. An empty page still carries the schema. */
            "2XX": {
                headers: {
                    /** @description Pass as `cursor` for the next page. Absent on the last page, which is how a client knows the walk is complete. */
                    "x-er-next-cursor"?: string;
                    /** @description The lake snapshot this page was read at. Every page of one walk carries the same value: the cursor pins it. */
                    "x-er-snapshot"?: number;
                    [name: string]: unknown;
                };
                content: {
                    "application/vnd.apache.arrow.stream": string;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_golden_records_by_entity_id: {
        parameters: {
            query?: {
                snapshot?: number;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GoldenDetail"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_golden_records_by_entity_id_enrich: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["EnrichOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_golden_records_by_entity_id_unmerge: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                entity_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    records: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UnmergeStaged"] | components["schemas"]["UnmergeApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_ignore_words: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        rows?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_datasets_by_ds_ignore_words: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    rows: {
                        dictionary: string;
                        word: string;
                    }[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        apply_job?: unknown;
                        rows?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_imports: {
        parameters: {
            query?: {
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description The source system. */
                source?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        items: unknown[];
                        next_cursor: string | null;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_imports: {
        parameters: {
            query?: {
                /** @description The source system. */
                source?: string;
                /** @description `upsert` (the default and only mode): rows add or replace by record key; nothing the file omits is deleted. */
                mode?: string;
            };
            header?: {
                /** @description Make the request safely retryable: the same key with the same payload returns the original receipt (with `Idempotent-Replayed: true`) and queues nothing; the same key with a different payload is a 409. Scoped to the dataset and source; at most 255 characters. */
                "Idempotency-Key"?: string;
            };
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "multipart/form-data": {
                    /** Format: binary */
                    file: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            402: components["responses"]["Error402"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            413: components["responses"]["Error413"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    /** @description `true` when this response replays the receipt of an earlier request with the same Idempotency-Key; absent on a first delivery. */
                    "Idempotent-Replayed"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryAccepted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_imports_recent: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description The source system. */
                source?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ImportReceipt"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_insights: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["InsightSeries"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_insights_sources: {
        parameters: {
            query?: {
                /** @description The run to report on; the newest when omitted. */
                run_id?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SourceInsights"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_jobs: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Only items in this state. */
                state?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["JobList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_jobs: {
        parameters: {
            query?: never;
            header?: {
                /** @description A retry key scoped to the workspace. Repeating the same dataset and job options returns the original job (with `Idempotent-Replayed: true`). Reusing a key for different work returns 409. Use 1–255 visible ASCII characters. */
                "Idempotency-Key"?: string;
            };
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    kind: string;
                    params?: {
                        segment?: string | null;
                        skip_ingest?: boolean;
                    } | null;
                    priority?: number;
                    segment?: string | null;
                };
            };
        };
        responses: {
            400: components["responses"]["Error400"];
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    /** @description `true` when the response returns a job created by an earlier request with the same Idempotency-Key. */
                    "Idempotent-Replayed"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Job"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_jobs_by_job_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                job_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Job"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_jobs_by_job_id_cancel: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                job_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Job"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_jobs_by_job_id_resume: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                job_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ResumeAccepted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_jobs_by_job_id_tasks: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                job_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TaskList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_jobs_by_job_id_tasks_by_task_id_clear: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                job_id: string;
                task_id: string;
            };
            cookie?: never;
        };
        requestBody?: {
            content: {
                "application/json": {
                    resource_class?: string | null;
                    retries?: number | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ClearAccepted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_labeling_next: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Upper bound on the probability band (0–1); a number. */
                max?: string;
                /** @description Lower bound on the probability band (0–1); a number, not below the review floor. */
                min?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LabelingQueue"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_labels: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Only labels from this origin (`human`, `reviewer`, `llm`). */
                origin?: string;
                /** @description Only labels with this verdict (`match`, `no_match`). */
                verdict?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LabelList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_labels: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    model_version?: string | null;
                    note?: string | null;
                    rec_a_key: string;
                    rec_b_key: string;
                    score_at_label?: number | null;
                    verdict: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PairLabel"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_lead_conversions: {
        parameters: {
            query?: {
                /** @description Only previews in this state. */
                status?: string;
                /** @description The `next_cursor` of the previous page. */
                cursor?: string;
                /** @description Maximum items, 1–200; default 50. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LeadConversionPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_lead_conversions_apply: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergesApplying"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_lead_conversions_decide: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    decision: string;
                    items: {
                        fingerprint: string;
                        id: string;
                    }[];
                    reason?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BatchDecisionOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_lexicon: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Lexicon"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_datasets_by_ds_lexicon: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    pairs: {
                        variant_a: string;
                        variant_b: string;
                    }[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LexiconSaved"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_mass_update: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    items: {
                        attribute: string;
                        clear?: boolean;
                        entity_id: string;
                        value?: string | null;
                    }[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedBatch"] | components["schemas"]["StagedBatchApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_match_preview: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MatchPreviewView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_match_scores: {
        parameters: {
            query?: {
                /** @description Upper bound on match probability (0–1); a number. */
                band_high?: string;
                /** @description Lower bound on match probability (0–1); a number. */
                band_low?: string;
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MatchScoresPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_merge_plans: {
        parameters: {
            query?: {
                /** @description `csv` for a text/csv export; JSON otherwise. */
                format?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description The master-election policy (default `most_attributes`). */
                policy?: string;
                /** @description Inclusive lower bound on the timestamp (any form `timestamptz` accepts). */
                since?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePlanList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_merge_previews: {
        parameters: {
            query?: {
                /** @description Only previews in this state. */
                status?: string;
                /** @description The `next_cursor` of the previous page. */
                cursor?: string;
                /** @description Maximum items, 1–200; default 50. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePreviewPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merge_previews_apply: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergesApplying"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merge_previews_decide: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    decision: string;
                    items: {
                        fingerprint: string;
                        id: string;
                    }[];
                    reason?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePreviewSummary"] | components["schemas"]["BatchDecisionOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merge_previews_generate: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["PreviewsGenerating"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                preview_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePreviewDetail"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_approve: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                preview_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    fingerprint: string;
                    reason?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePreviewSummary"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_reject: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                preview_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    fingerprint: string;
                    reason?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergePreviewSummary"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_restore: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                preview_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merge_previews_by_preview_id_restore: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                preview_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_merges: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    master: string;
                    overrides?: {
                        attribute: string;
                        clear?: boolean;
                        value?: string | null;
                    }[];
                    records: string[];
                    review_id?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedBatch"] | components["schemas"]["StagedBatchApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_metrics: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Metrics"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_models: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        active?: unknown;
                        items?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_models_compile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ModelCompiled"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_models_versions: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    model_json: string;
                    model_version_label: string;
                    name?: string | null;
                    provenance?: unknown | null;
                    tf_snapshot_id?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ModelSummary"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_models_by_name_versions_by_version: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                name: string;
                version: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ModelDetail"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_models_by_name_versions_by_version_activate: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                name: string;
                version: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        model_hash?: unknown;
                        name?: unknown;
                        state?: unknown;
                        version?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_models_by_name_versions_by_version_evaluation: {
        parameters: {
            query?: {
                /** @description The cut to evaluate at (0–1); the configured auto-merge threshold when omitted. */
                threshold?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
                name: string;
                version: number;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ModelEvaluation"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_profile: {
        parameters: {
            query?: {
                /** @description The source system. */
                source?: string;
                /** @description The corpus stage profiled. */
                subject?: string;
                /** @description Profile tier, 1 or 2; an integer (default 1). */
                tier?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Profile"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_profile: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": unknown;
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        job?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_profile_explain: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    source?: string | null;
                    subject: string;
                    tier: number;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_quality: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Quality"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_records: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RecordsByKey"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_delete: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_ingest: {
        parameters: {
            query?: never;
            header?: {
                /** @description Make the request safely retryable: the same key with the same payload returns the original receipt (with `Idempotent-Replayed: true`) and queues nothing; the same key with a different payload is a 409. Scoped to the dataset and source; at most 255 characters. */
                "Idempotency-Key"?: string;
            };
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    mode?: string | null;
                    records: unknown[];
                    source: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            402: components["responses"]["Error402"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            413: components["responses"]["Error413"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    /** @description `true` when this response replays the receipt of an earlier request with the same Idempotency-Key; absent on a first delivery. */
                    "Idempotent-Replayed"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryAccepted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_protect: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_suppress: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_undelete: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_unmatch: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UnmatchApplied"] | components["schemas"]["UnmatchStaged"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_unprotect: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_unsuppress: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_unverify: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    attribute?: string | null;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_records_verify: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    attribute?: string | null;
                    record_key?: string | null;
                    record_keys?: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedRecordsApplied"] | components["schemas"]["StagedRecords"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_resolve: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    limit?: number | null;
                    record: unknown;
                    source: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            413: components["responses"]["Error413"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ResolveResult"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_resume: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        name?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_reviews: {
        parameters: {
            query?: {
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description Upper bound on match probability (0–1); a number. */
                max_probability?: string;
                /** @description Lower bound on match probability (0–1); a number. */
                min_probability?: string;
                /** @description Only reviews escalated for this reason. */
                reason?: string;
                /** @description Only reviews in this status. */
                status?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReviewPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_reviews_bulk_resolve: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_now?: boolean;
                    items: {
                        resolution: string;
                        review_id: string;
                    }[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedBatch"] | components["schemas"]["StagedBatchApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_reviews_by_review_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                review_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReviewItem"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_reviews_by_review_id_merge_group: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                review_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReviewMergeGroup"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_reviews_by_review_id_recommend: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                review_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            502: components["responses"]["Error502"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_reviews_by_review_id_resolve: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                review_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    resolution: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Staged"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_reviews_by_review_id_undo_ai: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                review_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedBatchApplied"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_runs: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_runs_by_run_id_entity_events: {
        parameters: {
            query?: {
                /** @description The opaque `next_cursor` of the previous page; omit for the first page. */
                cursor?: string;
                /** @description Only events of this type. */
                event_type?: string;
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
                run_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunEventPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_s3_ingest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        bucket?: unknown;
                        prefix?: unknown;
                        sources?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_schedules: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScheduleItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_schedules: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    cron: string;
                    kind: string;
                    params?: unknown | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScheduleCreated"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_datasets_by_ds_schedules_by_schedule_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                schedule_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Deleted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    patch_orgs_by_org_datasets_by_ds_schedules_by_schedule_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                schedule_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    enabled: boolean;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScheduleToggled"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_segments: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        segments?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_source_activations: {
        parameters: {
            query?: never;
            header: {
                /** @description Required retry key scoped to this actor and dataset. Retrying the same review and CSV returns the original activation and jobs. A changed request returns 409. Use 1–255 visible ASCII characters. */
                "Idempotency-Key": string;
            };
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "multipart/form-data": {
                    /** Format: binary */
                    file: string;
                    review: {
                        base_version: number;
                        date_format: string;
                        mappings: {
                            attribute: string;
                            column: string;
                        }[];
                        name: string;
                        priority_rank: number;
                        record_id_column: string;
                        updated_at_column: string;
                    };
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            402: components["responses"]["Error402"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            413: components["responses"]["Error413"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    /** @description `true` when this response replays the receipt of an earlier request with the same Idempotency-Key; absent on a first delivery. */
                    "Idempotent-Replayed"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SourceActivationReceipt"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_source_activations_by_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SourceActivationReceipt"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_source_analysis: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    sample?: {
                        columns: {
                            distinct_ratio?: number | null;
                            distinct_ratio_approx?: number | null;
                            fill_rate: number;
                            length_avg?: number | null;
                            length_max?: number | null;
                            name: string;
                            padded_share?: number | null;
                            parses_as_boolean?: number | null;
                            parses_as_date?: number | null;
                            parses_as_integer?: number | null;
                            parses_as_number?: number | null;
                            parses_as_timestamp?: number | null;
                            shapes?: string[];
                        }[];
                        row_count: number;
                    } | null;
                    source?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_source_drafts: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    base_version: number;
                    date_format: string;
                    mappings: {
                        attribute: string;
                        column: string;
                    }[];
                    name: string;
                    priority_rank: number;
                    record_id_column: string;
                    updated_at_column: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfigDraftCreated"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_source_mapping: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    columns: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SourceMappingProposal"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_sources: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ConfiguredSources"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_staged: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StagedCount"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_survivorship_preview: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    entity_ids?: string[];
                    sample?: number | null;
                    yaml: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SurvivorshipPreview"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_survivorship_suggest: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    yaml?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_suspend: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        name?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_taggings: {
        parameters: {
            query?: {
                /** @description The subject kind (`entity`, `record`, …). */
                subject_type?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TaggingList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_tags_by_tag_id_apply: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                tag_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    subject_id: string;
                    subject_type: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagApplied"] | components["schemas"]["TagRemoved"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_tags_by_tag_id_subjects: {
        parameters: {
            query?: {
                /** @description Maximum items to return; an integer, clamped to the endpoint's range when out of it. */
                limit?: string;
                /** @description The subject kind (`entity`, `record`, …). */
                subject_type?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
                tag_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagSubjects"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_tags_by_tag_id_unapply: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                tag_id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    subject_id: string;
                    subject_type: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagApplied"] | components["schemas"]["TagRemoved"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_transforms_preview: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    attribute: string;
                    sample?: number | null;
                    source: string;
                    yaml: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TransformPreview"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_uploads: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    bytes: number;
                    sha256: string;
                    source: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            402: components["responses"]["Error402"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_uploads_by_upload_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                upload_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_datasets_by_ds_uploads_by_upload_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                upload_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UploadAborted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_uploads_by_upload_id_complete: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                upload_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            402: components["responses"]["Error402"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            410: components["responses"]["Error410"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    /** @description `true` when this response replays the receipt of an earlier request with the same Idempotency-Key; absent on a first delivery. */
                    "Idempotent-Replayed"?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryAccepted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_datasets_by_ds_uploads_by_upload_id_parts_by_part: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
                upload_id: string;
                part: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/octet-stream": string;
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            410: components["responses"]["Error410"];
            413: components["responses"]["Error413"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UploadPart"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_upsert_previews: {
        parameters: {
            query?: {
                /** @description Only previews in this state. */
                status?: string;
                /** @description The `next_cursor` of the previous page. */
                cursor?: string;
                /** @description Maximum items, 1–200; default 50. */
                limit?: string;
            };
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UpsertPreviewPage"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_upsert_previews_apply: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["MergesApplying"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_datasets_by_ds_upsert_previews_decide: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    decision: string;
                    items: {
                        fingerprint: string;
                        id: string;
                    }[];
                    reason?: string | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BatchDecisionOut"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_writeback_auto_approval: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoApprovalList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_datasets_by_ds_writeback_auto_approval: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    connection_id: string;
                    enabled: boolean;
                    max_members: number;
                    min_score: number;
                    object: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AutoApprovalView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_writeback_policies: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WritebackPolicyList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_datasets_by_ds_writeback_policies: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    connection_id: string;
                    election_policy?: string | null;
                    field_mapping: {
                        [key: string]: string;
                    };
                    object: string;
                    writeback_allowlist: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WritebackPolicyView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_datasets_by_ds_writeback_upsert_policies: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UpsertPolicyList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    put_orgs_by_org_datasets_by_ds_writeback_upsert_policies: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                ds: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    connection_id: string;
                    external_id_field: string;
                    field_mapping: {
                        [key: string]: string;
                    };
                    object: string;
                    sources: string[];
                    writeback_allowlist: string[];
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UpsertPolicyView"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    patch_orgs_by_org_resources: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    duckdb_memory_limit?: string | null;
                    duckdb_threads?: number | null;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OrgResources"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_resume: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        name?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_suspend: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        name?: unknown;
                        state?: unknown;
                    };
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_tags: {
        parameters: {
            query?: {
                /** @description With `subject_type`: only tags applied to this subject. */
                subject_id?: string;
                /** @description The subject kind (`entity`, `record`, …). */
                subject_type?: string;
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_tags: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    apply_min_role?: string | null;
                    description?: string | null;
                    name: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            409: components["responses"]["Error409"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Tag"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_tags_by_tag_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                tag_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["TagRetired"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_usage: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            503: components["responses"]["Error503"];
            /** @description Successful response. Payload types are described only at envelope granularity. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": unknown;
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_webhooks: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookItem"][];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    post_orgs_by_org_webhooks: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    dataset?: string | null;
                    events?: string[];
                    secret?: string | null;
                    url: string;
                };
            };
        };
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookCreated"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_webhooks_deliveries: {
        parameters: {
            query?: {
                webhook_id?: string;
                state?: string;
                limit?: number;
            };
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            422: components["responses"]["Error422"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookDeliveryList"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    get_orgs_by_org_webhooks_events: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["WebhookEventCatalog"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
    delete_orgs_by_org_webhooks_by_webhook_id: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                org: string;
                webhook_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            401: components["responses"]["Error401"];
            403: components["responses"]["Error403"];
            404: components["responses"]["Error404"];
            500: components["responses"]["Error500"];
            501: components["responses"]["Error501"];
            /** @description Successful response. */
            "2XX": {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Deleted"];
                };
            };
            /** @description Application error. Request-extractor or infrastructure rejections may use a different body. */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        detail: string;
                    };
                };
            };
        };
    };
}

