//! The one power-zone table (D-29): six Coggan-style zones plus a sweet-spot band,
//! as fractions of FTP. Everything that bins power (time in zones, main zone,
//! library categories, the ride chart and the Settings page) uses these limits.
//!
//! **Boundary convention:** upper bounds are inclusive. A power `p` is in the first
//! zone whose limit `l` satisfies `p <= l` (1e-9 tolerance), so 0.55 is Z1 and 0.56
//! is Z2. In whole percent, Z2 reads 56–75 %. Ramps are split exactly at the limits.
//!
//! The frontend keeps a copy for first paint and tests (`src/lib/chart.ts` `ZONES`).
//! A Vitest test reads this file and checks that the copy matches. Rust sends the
//! table at runtime in `AllSettings.zones`.

/// Number of power zones.
pub const ZONE_COUNT: usize = 6;

/// Upper bounds (fraction of FTP, inclusive) of zones 1–5. Above the last is Z6.
pub const ZONE_LIMITS: [f64; 5] = [0.55, 0.75, 0.90, 1.05, 1.20];

/// Zone names, Z1–Z6.
pub const ZONE_NAMES: [&str; ZONE_COUNT] = [
    "Recovery",
    "Endurance",
    "Tempo",
    "Threshold",
    "VO2max",
    "Anaerobic",
];

/// Sweet-spot band `(lo, hi]` (same convention as the zones: lower bound exclusive,
/// upper bound inclusive). In whole percent this is 88–94 % of FTP. It is cut out of
/// the top of Z3 and the bottom of Z4. It is only used for library categories; time
/// in zones stays on the six zones.
pub const SWEET_SPOT: (f64, f64) = (0.87, 0.94);

/// Upper bounds (inclusive) of the seven library category bands: recovery, endurance,
/// tempo, sweet spot, threshold, VO2max; above the last is anaerobic. Derived from
/// [`ZONE_LIMITS`] and [`SWEET_SPOT`].
pub const CATEGORY_LIMITS: [f64; 6] = [
    ZONE_LIMITS[0],
    ZONE_LIMITS[1],
    SWEET_SPOT.0,
    SWEET_SPOT.1,
    ZONE_LIMITS[3],
    ZONE_LIMITS[4],
];

const EPS: f64 = 1e-9;

/// Index of the band holding a steady power `p`, for the given upper `limits`
/// (inclusive). The result is in `0..=limits.len()`.
pub fn band_index(limits: &[f64], p: f64) -> usize {
    limits
        .iter()
        .position(|&l| p <= l + EPS)
        .unwrap_or(limits.len())
}

/// Zone index (0-based, `0..6`) of a steady power.
pub fn zone_index(p: f64) -> usize {
    band_index(&ZONE_LIMITS, p)
}

/// Adds the `d` seconds of a linear target `a → b` to `out`, one entry per band
/// (`out.len() == limits.len() + 1`). A steady target goes to [`band_index`]. A ramp
/// is split in proportion to the power range in each band.
pub fn add_to_bands(out: &mut [f64], limits: &[f64], a: f64, b: f64, d: f64) {
    debug_assert_eq!(out.len(), limits.len() + 1);
    if d <= 0.0 {
        return;
    }
    if (b - a).abs() < 1e-12 {
        out[band_index(limits, a)] += d;
        return;
    }
    let (lo, hi) = (a.min(b), a.max(b));
    for (i, slot) in out.iter_mut().enumerate() {
        let lo_b = if i == 0 { f64::NEG_INFINITY } else { limits[i - 1] };
        let hi_b = limits.get(i).copied().unwrap_or(f64::INFINITY);
        let overlap = hi.min(hi_b) - lo.max(lo_b);
        if overlap > 0.0 {
            *slot += d * overlap / (hi - lo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_the_decided_one() {
        // D-29. src/lib/zones.test.ts checks the TypeScript copy against this file.
        assert_eq!(ZONE_LIMITS, [0.55, 0.75, 0.90, 1.05, 1.20]);
        assert_eq!(SWEET_SPOT, (0.87, 0.94));
        assert_eq!(CATEGORY_LIMITS, [0.55, 0.75, 0.87, 0.94, 1.05, 1.20]);
    }

    #[test]
    fn inclusive_upper_bounds() {
        for (power, zone) in [
            (0.0, 0),
            (0.55, 0),
            (0.56, 1),
            (0.75, 1),
            (0.90, 2),
            (1.05, 3),
            (1.20, 4),
            (1.21, 5),
        ] {
            assert_eq!(zone_index(power), zone, "{power}");
        }
        for (power, category) in [(0.87, 2), (0.88, 3), (0.94, 3), (0.95, 4)] {
            assert_eq!(band_index(&CATEGORY_LIMITS, power), category, "{power}");
        }
    }

    #[test]
    fn ramps_split_exactly() {
        let mut z = [0.0; ZONE_COUNT];
        add_to_bands(&mut z, &ZONE_LIMITS, 1.1, 0.9, 100.0);
        assert!((z[3] - 75.0).abs() < 1e-9 && (z[4] - 25.0).abs() < 1e-9);
        assert_eq!(z.iter().sum::<f64>(), 100.0);
        add_to_bands(&mut z, &ZONE_LIMITS, 0.5, 0.5, 0.0);
        assert_eq!(z[0], 0.0);
    }
}
