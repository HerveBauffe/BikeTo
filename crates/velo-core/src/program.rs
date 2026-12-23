//! The interface between a workout and the ride engine.
//!
//! `workout::Timeline` (built once with `Workout::timeline()`) implements it;
//! `ride::RideEngine` consumes it. `Workout` also implements it, but rebuilds
//! the timeline on every call, so don't hand a `Workout` to the engine. Keep it
//! small and stable: change it only for a strong reason.

/// A timeline of segments the ride engine plays. Times are in seconds from the
/// start of the workout; power values are fractions of FTP (1.0 = 100 % FTP).
pub trait Program {
    /// Total duration in seconds.
    fn duration_s(&self) -> f64;

    /// Number of flattened segments (repeats expanded: each on/off is a segment).
    fn segment_count(&self) -> usize;

    /// Start time of segment `index`, in seconds. Any `index >= segment_count()`
    /// returns `duration_s()`.
    fn segment_start_s(&self, index: usize) -> f64;

    /// Index of the segment playing at time `t` (clamped to the last segment;
    /// `None` only for an empty program).
    fn segment_at(&self, t: f64) -> Option<usize>;

    /// Target power at time `t` as a fraction of FTP. Ramps are linear within
    /// their segment. `None` means free ride (no ERG target) at that time.
    fn power_at(&self, t: f64) -> Option<f64>;

    /// Target cadence in rpm at time `t`, if the segment specifies one.
    fn cadence_at(&self, t: f64) -> Option<u16>;

    /// Text cues whose display time falls in `[from, to)`, as (time_s, message).
    fn cues_between(&self, from: f64, to: f64) -> Vec<(f64, String)>;
}
