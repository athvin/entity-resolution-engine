//! DataFusion planning against the entity analyser's schema catalog.

pub(crate) mod datafusion_bridge;
mod error;
mod schema;
mod types;

pub(crate) use datafusion_bridge::planner::plan_statement;
pub use datafusion_bridge::provider::{FunctionRegistry, SqlProvider, UserFunctionStub};
pub use schema::{RelSchema, SchemaCatalog};
pub use types::{ColumnProvenance, FloatBitWidth, IntBitWidth, Nullability, SqlType, TypedColumn};
