//! Geometry of the overlay scrollbar of the process list. Pure functions: the view reads the
//! scroll state and turns the results into elements.

/// Width of the thumb in logical pixels. Slim, so it stays clear of the Network values.
pub const THUMB_WIDTH: f32 = 6.;
/// Shortest thumb, so a very long list still has a grabbable thumb.
pub const MIN_THUMB_LEN: f32 = 24.;

/// Where the thumb sits along the track, in logical pixels from the track's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    pub top: f32,
    pub len: f32,
}

/// Thumb for a list with `content` pixels of rows in a `viewport`-high window, scrolled down by
/// `scrolled` pixels, drawn on a `track` of the given height. `None` when nothing scrolls.
pub fn thumb_geometry(track: f32, viewport: f32, content: f32, scrolled: f32) -> Option<Thumb> {
    let finite = [track, viewport, content, scrolled]
        .iter()
        .all(|v| v.is_finite());
    if !finite || track <= 0. || viewport <= 0. || content <= viewport {
        return None;
    }
    let max_scroll = content - viewport;
    let len = (track * viewport / content).clamp(MIN_THUMB_LEN.min(track), track);
    let travel = track - len;
    let ratio = (scrolled / max_scroll).clamp(0., 1.);
    Some(Thumb {
        top: travel * ratio,
        len,
    })
}

/// Scroll position (pixels scrolled down) for a thumb whose top is at `top` on the track.
/// The inverse of `thumb_geometry`, used while dragging. `0` when nothing scrolls.
pub fn scrolled_for_top(track: f32, viewport: f32, content: f32, top: f32) -> f32 {
    let Some(thumb) = thumb_geometry(track, viewport, content, 0.) else {
        return 0.;
    };
    let travel = track - thumb.len;
    if travel <= 0. || !top.is_finite() {
        return 0.;
    }
    (top.clamp(0., travel) / travel) * (content - viewport)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_thumb_when_everything_fits() {
        assert_eq!(thumb_geometry(400., 400., 400., 0.), None);
        assert_eq!(thumb_geometry(400., 400., 300., 0.), None);
    }

    #[test]
    fn no_thumb_for_degenerate_input() {
        assert_eq!(thumb_geometry(0., 200., 400., 0.), None);
        assert_eq!(thumb_geometry(400., 0., 400., 0.), None);
        assert_eq!(thumb_geometry(400., 200., f32::NAN, 0.), None);
        assert_eq!(thumb_geometry(400., 200., 400., f32::NAN), None);
    }

    #[test]
    fn thumb_length_is_the_visible_share_of_the_track() {
        let t = thumb_geometry(400., 200., 400., 0.).expect("scrollable");
        assert_eq!(t, Thumb { top: 0., len: 200. });
    }

    #[test]
    fn thumb_reaches_the_bottom_at_the_end_of_the_list() {
        let t = thumb_geometry(400., 200., 400., 200.).expect("scrollable");
        assert_eq!(
            t,
            Thumb {
                top: 200.,
                len: 200.
            }
        );
    }

    #[test]
    fn thumb_moves_linearly_and_is_clamped_to_the_range() {
        let mid = thumb_geometry(400., 200., 400., 100.).expect("scrollable");
        assert_eq!(mid.top, 100.);
        let past_end = thumb_geometry(400., 200., 400., 9_999.).expect("scrollable");
        assert_eq!(past_end.top, 200.);
        let before_start = thumb_geometry(400., 200., 400., -50.).expect("scrollable");
        assert_eq!(before_start.top, 0.);
    }

    #[test]
    fn thumb_has_a_minimum_length_on_very_long_lists() {
        let t = thumb_geometry(400., 100., 1_000_000., 0.).expect("scrollable");
        assert_eq!(t.len, MIN_THUMB_LEN);
        assert!(t.top + t.len <= 400.);
    }

    #[test]
    fn thumb_never_leaves_the_track() {
        let short_track = thumb_geometry(10., 100., 1_000_000., 999_999.).expect("scrollable");
        assert!(short_track.len <= 10.);
        assert!(short_track.top + short_track.len <= 10. + f32::EPSILON);
    }

    #[test]
    fn dragging_the_thumb_maps_back_to_a_scroll_position() {
        // Track 400, thumb 200 long: the thumb travels 200 px while the list scrolls 200 px.
        assert_eq!(scrolled_for_top(400., 200., 400., 0.), 0.);
        assert_eq!(scrolled_for_top(400., 200., 400., 100.), 100.);
        assert_eq!(scrolled_for_top(400., 200., 400., 200.), 200.);
        assert_eq!(scrolled_for_top(400., 200., 400., 9_999.), 200.);
    }

    #[test]
    fn scroll_and_thumb_round_trip() {
        for scrolled in [0., 37., 123.5, 200.] {
            let t = thumb_geometry(400., 200., 400., scrolled).expect("scrollable");
            let back = scrolled_for_top(400., 200., 400., t.top);
            assert!((back - scrolled).abs() < 1e-3, "{scrolled} -> {back}");
        }
    }
}
