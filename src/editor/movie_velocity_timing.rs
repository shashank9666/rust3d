//! Timing for the single-shade motion-vector blur. It uses the same shot
//! bounds and source retime as the sampled shutter but carries an asymmetric
//! shutter fraction so open/close-aligned exposures do not shift by half.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Exposure {
    pub reference: f32,
    pub open: f32,
    pub close: f32,
    pub past_fraction: f32,
}

pub(super) fn for_bounds(
    reference: f64,
    valid_start: f64,
    valid_end: f64,
    // Measured in source frames, after the edit-time shutter is retimed.
    before: f64,
    after: f64,
) -> Option<Exposure> {
    if ![reference, valid_start, valid_end, before, after]
        .into_iter().all(f64::is_finite)
        || valid_start > reference
        || valid_end < reference
        || before < 0.
        || after < 0.
    {
        return None;
    }
    let open = (reference - before).max(valid_start);
    let close = (reference + after).min(valid_end);
    // The vector renderer evaluates poses at f32 subframes. If rounding would
    // make both endpoints identical, skip the velocity pass; there is no blur.
    if (close as f32) <= (open as f32) {
        return None;
    }
    Some(Exposure {
        reference: reference as f32,
        open: open as f32,
        close: close as f32,
        past_fraction: ((reference - open) / (close - open)).clamp(0., 1.) as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_exposure_clips_to_a_cut_without_sampling_another_camera() {
        let middle = for_bounds(18., 17., 25., 0.25, 0.25).unwrap();
        assert_eq!(middle, Exposure { reference: 18., open: 17.75, close: 18.25, past_fraction: 0.5 });
        let cut = for_bounds(17., 17., 25., 0.25, 0.25).unwrap();
        assert_eq!(cut, Exposure { reference: 17., open: 17., close: 17.25, past_fraction: 0. });
        let tail = for_bounds(25., 17., 25., 0.25, 0.25).unwrap();
        assert_eq!(tail, Exposure { reference: 25., open: 24.75, close: 25., past_fraction: 1. });
    }

    #[test]
    fn fast_exposure_handles_quarter_speed_and_open_or_close_alignment() {
        let quarter = 0.5 * 0.25;
        let open = for_bounds(4.125, 4., 5., 0., quarter).unwrap();
        assert_eq!(open.close - open.open, 0.125);
        assert_eq!(open.past_fraction, 0.);
        let close = for_bounds(4.125, 4., 5., quarter, 0.).unwrap();
        assert_eq!(close.close - close.open, 0.125);
        assert_eq!(close.past_fraction, 1.);
    }

    #[test]
    fn zero_rounded_and_invalid_intervals_do_not_create_motion() {
        assert!(for_bounds(20., 0., 100., 0., 0.).is_none());
        assert!(for_bounds(20., 0., 10., 0.25, 0.25).is_none());
        assert!(for_bounds(20., 0., 100., -0.25, 0.25).is_none());
        assert!(for_bounds(20., 0., 100., 0.25, f64::NAN).is_none());
        assert!(for_bounds(10_000., 0., 36_000., 1e-8, 1e-8).is_none());
    }
}
