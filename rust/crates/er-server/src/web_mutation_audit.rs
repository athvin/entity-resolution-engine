//! The successful mutation event retained when staff act within a workspace.

use axum::http::{HeaderMap, Method};
use er_entities::erweb::{audit, sessions};
use er_ids::{IdFactory, UlidFactory};
use serde_json::json;
use tokio_postgres::GenericClient;

const ACTION: &str = "impersonated.mutation";

pub(crate) struct ImpersonatedMutation {
    user_id: String,
    session_id: String,
    org: String,
    role: String,
    trace_id: Option<String>,
    method: Method,
    path: String,
}

impl ImpersonatedMutation {
    pub(crate) fn for_dataset_post(
        session: &sessions::read::IdentityRow,
        org: &str,
        ds: &str,
        suffix: &str,
        headers: &HeaderMap,
    ) -> Option<Self> {
        Self::for_workspace(
            session,
            org,
            Method::POST,
            format!("/v1/orgs/{org}/datasets/{ds}{suffix}"),
            headers,
        )
    }

    pub(crate) fn for_workspace(
        session: &sessions::read::IdentityRow,
        org: &str,
        method: Method,
        path: String,
        headers: &HeaderMap,
    ) -> Option<Self> {
        if !session.super_admin || session.acting_org.as_deref() != Some(org) {
            return None;
        }
        let role = session.acting_role.clone()?;
        let trace_id = er_obs::current_trace_id().or_else(|| {
            crate::forwarded_traceparent_header(headers)
                .and_then(|header| header.split('-').nth(1).map(str::to_string))
        });
        Some(Self {
            user_id: session.user_id.clone(),
            session_id: session.session_id.clone(),
            org: org.to_owned(),
            role,
            trace_id,
            method,
            path,
        })
    }

    pub(crate) async fn record(
        &self,
        client: &impl GenericClient,
    ) -> Result<(), tokio_postgres::Error> {
        audit::create::web_event(
            client,
            &UlidFactory.new_id().to_ascii_lowercase(),
            &self.user_id,
            Some(&self.org),
            &self.role,
            true,
            ACTION,
            &json!({ "method": self.method.as_str(), "path": self.path }),
            self.trace_id.as_deref(),
            Some(&self.session_id),
        )
        .await?;
        Ok(())
    }

    pub(crate) fn log_success() {
        tracing::info!(event = "er.audit.impersonation", action = ACTION);
    }
}
