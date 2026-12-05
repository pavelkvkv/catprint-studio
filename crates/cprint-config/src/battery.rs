//! Battery estimation: firmware voltage correction, SOC curve and thresholds.

use serde::{Deserialize, Serialize};

use crate::profile::BatteryConfig;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BatteryLevel {
    Ok,
    Warn,
    Critical,
}

/// Raw firmware millivolts corrected to a single cell's millivolts.
pub fn cell_voltage_mv(volt_raw_mv: u32, b: &BatteryConfig) -> f32 {
    let cells = if b.cells == 0 { 1.0 } else { b.cells as f32 };
    let scale = if b.volt_scale.is_finite() && b.volt_scale >= 0.0 {
        b.volt_scale
    } else {
        0.5
    };
    volt_raw_mv as f32 * scale / cells
}

/// Corrected voltage of one cell in volts.
pub fn corrected_voltage_v(b: &BatteryConfig, volt_raw_mv: u32) -> f32 {
    cell_voltage_mv(volt_raw_mv, b) / 1000.0
}

/// Linear interpolation of the profile's `(volts, percent)` curve. Values
/// outside the table are clamped to its endpoints; the result is always 0..100.
pub fn soc_for_voltage(curve: &[(f32, f32)], voltage_v: f32) -> f32 {
    let mut points: Vec<(f32, f32)> = curve
        .iter()
        .copied()
        .filter(|(v, p)| v.is_finite() && p.is_finite())
        .collect();
    if points.is_empty() {
        return 0.0;
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));

    if voltage_v <= points[0].0 {
        return points[0].1.clamp(0.0, 100.0);
    }
    if voltage_v >= points[points.len() - 1].0 {
        return points[points.len() - 1].1.clamp(0.0, 100.0);
    }
    for window in points.windows(2) {
        let (v0, p0) = window[0];
        let (v1, p1) = window[1];
        if voltage_v <= v1 {
            if v1 == v0 {
                return p1.clamp(0.0, 100.0);
            }
            let fraction = (voltage_v - v0) / (v1 - v0);
            return (p0 + fraction * (p1 - p0)).clamp(0.0, 100.0);
        }
    }
    0.0
}

/// Estimated state of charge in percent from raw firmware millivolts.
pub fn soc_percent(b: &BatteryConfig, volt_raw_mv: u32) -> f32 {
    soc_for_voltage(&b.curve, corrected_voltage_v(b, volt_raw_mv))
}

/// Warning thresholds are compared against the corrected *cell* voltage.
pub fn battery_level(b: &BatteryConfig, volt_raw_mv: u32) -> BatteryLevel {
    let volts = corrected_voltage_v(b, volt_raw_mv);
    if volts < b.crit_v {
        BatteryLevel::Critical
    } else if volts < b.warn_v {
        BatteryLevel::Warn
    } else {
        BatteryLevel::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{default_1s_curve, BatteryConfig};

    #[test]
    fn one_cell_with_half_scale_corrects_reported_voltage() {
        let b = BatteryConfig::default();
        assert_eq!(b.cells, 1);
        assert_eq!(b.volt_scale, 0.5);
        assert_eq!(cell_voltage_mv(8200, &b), 4100.0);
        assert_eq!(corrected_voltage_v(&b, 8200), 4.1);
        assert_eq!(cell_voltage_mv(8060, &b), 4030.0);
    }

    #[test]
    fn raw_8200_mv_maps_to_about_90_percent() {
        let b = BatteryConfig::default();
        let soc = soc_percent(&b, 8200);
        assert!((soc - 92.0).abs() < 0.01);
        assert!((soc - 90.0).abs() <= 5.0);
        assert_eq!(battery_level(&b, 8200), BatteryLevel::Ok);
    }

    #[test]
    fn two_cells_without_divider_use_full_total_voltage() {
        let b = BatteryConfig {
            cells: 2,
            volt_scale: 1.0,
            ..BatteryConfig::default()
        };
        assert_eq!(cell_voltage_mv(8200, &b), 4100.0);
        assert_eq!(corrected_voltage_v(&b, 8200), 4.1);
        assert_eq!(battery_level(&b, 8200), BatteryLevel::Ok);
        // 7100 mV total across two cells is 3.55 V per cell: warning.
        assert_eq!(cell_voltage_mv(7100, &b), 3550.0);
        assert_eq!(battery_level(&b, 7100), BatteryLevel::Warn);
    }

    #[test]
    fn warning_and_critical_thresholds_use_corrected_volts() {
        let b = BatteryConfig::default();
        assert_eq!(battery_level(&b, 8400), BatteryLevel::Ok);
        assert_eq!(battery_level(&b, 7198), BatteryLevel::Warn); // 3.599 V
        assert_eq!(battery_level(&b, 7000), BatteryLevel::Warn); // 3.50 V
        assert_eq!(battery_level(&b, 6880), BatteryLevel::Critical); // 3.44 V
    }

    #[test]
    fn curve_interpolates_linearly_and_ignores_order() {
        let curve = vec![(4.0, 100.0), (3.0, 0.0)];
        assert_eq!(soc_for_voltage(&curve, 3.5), 50.0);
        assert_eq!(soc_for_voltage(&curve, 3.25), 25.0);
        assert_eq!(soc_for_voltage(&[], 3.5), 0.0);
    }

    #[test]
    fn curve_output_is_clamped_at_both_ends() {
        let curve = default_1s_curve();
        assert_eq!(soc_for_voltage(&curve, 1.0), 0.0);
        assert_eq!(soc_for_voltage(&curve, 6.0), 100.0);
        let b = BatteryConfig {
            curve: vec![(3.5, -20.0), (4.2, 150.0)],
            ..BatteryConfig::default()
        };
        assert_eq!(soc_percent(&b, 7000), 0.0);
        assert_eq!(soc_percent(&b, 8400), 100.0);
    }

    #[test]
    fn zero_cells_does_not_panic() {
        let b = BatteryConfig {
            cells: 0,
            ..BatteryConfig::default()
        };
        assert_eq!(cell_voltage_mv(8200, &b), 4100.0);
        assert!(soc_percent(&b, 8200).is_finite());
    }
}
