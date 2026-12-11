//! Resolve the Records search inside one pinned workspace read.

use arrow::array::StringArray;
use er_config::EntityType;
use er_entities::execution::Executor;

use crate::read::{self, MAX_LIMIT};

const MAX_EDIT_SELECTION: usize = 2_000;

pub(super) struct MassEditSelection {
    pub entity_ids: Vec<String>,
    pub capped: bool,
}

/// Resolve exactly the same search as Records. Fetch one additional entity to
/// distinguish an exact-size selection from a truncated one.
pub(super) fn match_golden_selection(
    executor: &impl Executor,
    entity_type: EntityType,
    snapshot: i64,
    search: Option<&str>,
) -> Result<MassEditSelection, String> {
    let mut ids = Vec::new();
    let mut after = None;
    loop {
        let remaining = MAX_EDIT_SELECTION + 1 - ids.len();
        let limit = i64::try_from(remaining).unwrap_or(MAX_LIMIT).min(MAX_LIMIT);
        let page = read::golden_arrow_page_with_executor(
            executor,
            entity_type,
            snapshot,
            search,
            after.as_deref(),
            limit,
        )?;
        for batch in page.batches {
            let column = batch
                .column(0)
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or("golden record entity_id is not Utf8")?;
            ids.extend(column.iter().flatten().map(str::to_owned));
        }
        if ids.len() > MAX_EDIT_SELECTION {
            ids.truncate(MAX_EDIT_SELECTION);
            return Ok(MassEditSelection {
                entity_ids: ids,
                capped: true,
            });
        }
        let Some(cursor) = page.next_cursor else {
            return Ok(MassEditSelection {
                entity_ids: ids,
                capped: false,
            });
        };
        after = Some(
            read::decode_cursor(&cursor)
                .ok_or("golden record read emitted an invalid cursor")?
                .key,
        );
    }
}
