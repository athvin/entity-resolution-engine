//! er-ai's tests, as modules of one target (sccache cannot cache a final link,
//! so the workspace keeps one test binary per crate).

mod adjudicate;
mod anthropic;
mod config_assist;
mod mock;
mod source_analysis;
mod survivorship;
