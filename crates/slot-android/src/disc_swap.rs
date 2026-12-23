//! Multi-disc stepping and inline menu value formatting for optical games.

/// Next disc index when stepping forward or backward in a multi-disc playlist.
/// Per the libretro disk-control spec, `current >= count` (e.g. `count` or
/// `u32::MAX`) means no disc is inserted: start cleanly at Disc 1 (`0`).
pub(crate) fn next_disc_index(current: usize, count: usize, forward: bool) -> Option<usize> {
    if count <= 1 {
        return None;
    }
    if current >= count {
        return Some(0);
    }
    Some(if forward {
        (current + 1) % count
    } else {
        (current + count - 1) % count
    })
}

/// Inline value label shown beside `PauseRow::DiscSwap` in the game menu.
pub(crate) fn disc_swap_value_text(index: usize, count: usize) -> Option<String> {
    if count <= 1 {
        return None;
    }
    if index < count {
        Some(format!("DISC {} / {}", index + 1, count))
    } else {
        Some(format!("NONE / {}", count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_swap_steps_cleanly_and_recovers_from_no_disc_inserted() {
        assert_eq!(next_disc_index(0, 0, true), None);
        assert_eq!(next_disc_index(0, 1, true), None);
        assert_eq!(next_disc_index(0, 1, false), None);

        // Normal forward and backward wrap on a 3-disc set.
        assert_eq!(next_disc_index(0, 3, true), Some(1));
        assert_eq!(next_disc_index(2, 3, true), Some(0));
        assert_eq!(next_disc_index(0, 3, false), Some(2));
        assert_eq!(next_disc_index(2, 3, false), Some(1));

        // Libretro "no disc inserted" sentinels (count, u32::MAX) always start at index 0.
        assert_eq!(next_disc_index(3, 3, true), Some(0));
        assert_eq!(next_disc_index(3, 3, false), Some(0));
        assert_eq!(next_disc_index(u32::MAX as usize, 3, true), Some(0));
        assert_eq!(next_disc_index(u32::MAX as usize, 3, false), Some(0));
    }

    #[test]
    fn disc_swap_row_value_shows_current_disc_or_none_for_multi_disc_games() {
        assert_eq!(disc_swap_value_text(0, 0), None);
        assert_eq!(disc_swap_value_text(0, 1), None);
        assert_eq!(disc_swap_value_text(0, 3).as_deref(), Some("DISC 1 / 3"));
        assert_eq!(disc_swap_value_text(2, 3).as_deref(), Some("DISC 3 / 3"));
        assert_eq!(disc_swap_value_text(3, 3).as_deref(), Some("NONE / 3"));
        assert_eq!(
            disc_swap_value_text(u32::MAX as usize, 4).as_deref(),
            Some("NONE / 4")
        );
    }
}
