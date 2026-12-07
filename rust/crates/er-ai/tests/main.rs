//! er-ai's tests, as modules of one target (sccache cannot cache a final link,
//! so the workspace keeps one test binary per crate).

mod adjudicate;
mod anthropic;
mod bedrock;
mod config_assist;
mod enrich;
mod mock;
mod narrate;
mod source_analysis;
mod survivorship;
