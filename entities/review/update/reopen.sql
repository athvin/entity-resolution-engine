UPDATE lake.main.review_queue SET status = 'open', resolved_at = NULL,
    updated_at = $reopened_at::timestamp
WHERE id = $review_id
