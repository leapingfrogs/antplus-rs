//! Rollover-safe delta calculations for ANT+ accumulated values.

/// Calculate delta for 8-bit counter (rolls over at 256)
#[must_use]
pub fn delta_u8(prev: u8, curr: u8) -> u8 {
    curr.wrapping_sub(prev)
}

/// Calculate delta for 16-bit counter (rolls over at 65536)
#[must_use]
pub fn delta_u16(prev: u16, curr: u16) -> u16 {
    curr.wrapping_sub(prev)
}

/// Calculate average power from accumulated values.
/// Returns None if event count delta is 0 (no new events).
#[must_use]
pub fn average_power(
    prev_accumulated: u16,
    curr_accumulated: u16,
    prev_event_count: u8,
    curr_event_count: u8,
) -> Option<u16> {
    let event_delta = delta_u8(prev_event_count, curr_event_count);
    if event_delta == 0 {
        return None;
    }
    let power_delta = delta_u16(prev_accumulated, curr_accumulated);
    Some((u32::from(power_delta) / u32::from(event_delta)) as u16)
}

/// Calculate power from torque data per ANT+ FE-C spec.
/// Returns None if any delta is 0 (no new events).
///
/// Formula: P = (π × `ΔTorque` × `ΔWheelTicks` × 2048) / (16 × `ΔEvents` × `ΔPeriod`)
/// Where torque is in 1/32 Nm units and period is in 1/2048s units.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn power_from_torque(
    prev_torque: u16,
    curr_torque: u16,
    prev_wheel_ticks: u8,
    curr_wheel_ticks: u8,
    prev_wheel_period: u16,
    curr_wheel_period: u16,
    prev_event_count: u8,
    curr_event_count: u8,
) -> Option<u16> {
    let event_delta = delta_u8(prev_event_count, curr_event_count);
    let tick_delta = delta_u8(prev_wheel_ticks, curr_wheel_ticks);
    let period_delta = delta_u16(prev_wheel_period, curr_wheel_period);
    let torque_delta = delta_u16(prev_torque, curr_torque);

    if event_delta == 0 || period_delta == 0 {
        return None;
    }

    // P = (π × torque_delta × tick_delta × 2048) / (16 × event_delta × period_delta)
    // Simplify: P = (π × torque_delta × tick_delta × 128) / (event_delta × period_delta)
    // Use fixed-point: π ≈ 3.14159, multiply by 128 = 402.12 ≈ 402
    let numerator = 402u64 * u64::from(torque_delta) * u64::from(tick_delta);
    let denominator = u64::from(event_delta) * u64::from(period_delta);

    Some((numerator / denominator) as u16)
}

/// Calculate wheel speed from torque page data.
/// Returns speed in mm/s (to preserve precision before conversion to m/s).
///
/// Formula: Speed = Circumference × `ΔWheelTicks` × 2048 / `ΔWheelPeriod`
#[must_use]
pub fn wheel_speed_mm_s(
    prev_wheel_ticks: u8,
    curr_wheel_ticks: u8,
    prev_wheel_period: u16,
    curr_wheel_period: u16,
    wheel_circumference_mm: u16,
) -> Option<u32> {
    let tick_delta = delta_u8(prev_wheel_ticks, curr_wheel_ticks);
    let period_delta = delta_u16(prev_wheel_period, curr_wheel_period);

    if period_delta == 0 {
        return None;
    }

    // Speed (mm/s) = circumference_mm × tick_delta × 2048 / period_delta
    let numerator = u64::from(wheel_circumference_mm) * u64::from(tick_delta) * 2048;
    let denominator = u64::from(period_delta);

    Some((numerator / denominator) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_delta_u8_no_rollover() {
        assert_eq!(delta_u8(10, 15), 5);
    }

    #[test]
    fn test_delta_u8_rollover() {
        // 250 -> 5 = 11 events
        assert_eq!(delta_u8(250, 5), 11);
    }

    #[test]
    fn test_delta_u8_max_rollover() {
        // 255 -> 0 = 1 event
        assert_eq!(delta_u8(255, 0), 1);
    }

    #[test]
    fn test_delta_u16_no_rollover() {
        assert_eq!(delta_u16(1000, 1500), 500);
    }

    #[test]
    fn test_delta_u16_rollover() {
        // 65530 -> 10 = 16 units
        assert_eq!(delta_u16(65530, 10), 16);
    }

    #[test]
    fn test_average_power_simple() {
        // 100W over 2 events = 50W average
        assert_eq!(average_power(0, 100, 0, 2), Some(50));
    }

    #[test]
    fn test_average_power_with_power_rollover() {
        // Power: 65530 -> 10 = 16W delta
        // Events: 0 -> 4 = 4 event delta
        // Average: 16/4 = 4W
        assert_eq!(average_power(65530, 10, 0, 4), Some(4));
    }

    #[test]
    fn test_average_power_with_event_rollover() {
        // Power: 0 -> 100 = 100W delta
        // Events: 254 -> 4 = 6 event delta
        // Average: 100/6 = 16W
        assert_eq!(average_power(0, 100, 254, 4), Some(16));
    }

    #[test]
    fn test_average_power_both_rollover() {
        // Power: 65530 -> 10 = 16W delta
        // Events: 254 -> 2 = 4 event delta
        // Average: 16/4 = 4W
        assert_eq!(average_power(65530, 10, 254, 2), Some(4));
    }

    #[test]
    fn test_average_power_zero_events() {
        assert_eq!(average_power(100, 200, 5, 5), None);
    }

    #[test]
    fn test_power_from_torque() {
        // 8 wheel ticks, 2 seconds period, 4 events
        // Accumulated torque = 1024 units = 32 Nm total over 4 events
        // Average Torque = (1024/32) / 4 = 8 Nm
        // Angular velocity ω = 2π × 8 / (4096/2048) = 2π × 8 / 2 = 8π rad/s
        // Power = 8 Nm × 8π rad/s = 64π ≈ 201W
        let power = power_from_torque(
            0, 1024, // torque: 0 -> 1024 (32 Nm × 32 = 1024 units total)
            0, 8, // ticks: 0 -> 8
            0, 4096, // period: 0 -> 4096 (2s × 2048 = 4096 units)
            0, 4, // events: 0 -> 4
        );
        // Expected: 64π ≈ 201W
        assert!(power.is_some());
        let p = power.unwrap();
        assert!(
            p > 190 && p < 220,
            "Power {p} not in expected range (190-220)"
        );
    }

    #[test]
    fn test_wheel_speed() {
        // 8 revolutions in 2 seconds with 2096mm circumference
        // Speed = 2096 × 8 / 2 = 8384 mm/s = 8.384 m/s ≈ 30.2 km/h
        let speed = wheel_speed_mm_s(0, 8, 0, 4096, 2096);
        assert_eq!(speed, Some(8384));
    }

    #[test]
    fn test_power_from_torque_zero_period() {
        let power = power_from_torque(0, 100, 0, 8, 0, 0, 0, 4);
        assert_eq!(power, None);
    }

    #[test]
    fn test_power_from_torque_zero_events() {
        let power = power_from_torque(0, 100, 0, 8, 0, 4096, 5, 5);
        assert_eq!(power, None);
    }

    #[test]
    fn test_wheel_speed_zero_period() {
        let speed = wheel_speed_mm_s(0, 8, 0, 0, 2096);
        assert_eq!(speed, None);
    }

    #[test]
    fn test_power_from_torque_with_rollover() {
        // Test with values that wrap around
        // torque: 65530 -> 10 = 16 units delta
        // ticks: 250 -> 5 = 11 ticks delta
        // period: 65530 -> 10 = 16 units delta
        // events: 254 -> 2 = 4 events delta
        let power = power_from_torque(65530, 10, 250, 5, 65530, 10, 254, 2);
        // P = 402 × 16 × 11 / (4 × 16) = 70752 / 64 = 1105
        assert_eq!(power, Some(1105));
    }

    #[test]
    fn test_wheel_speed_with_rollover() {
        // ticks: 250 -> 5 = 11 ticks delta (wrapping)
        // period: 65530 -> 10 = 16 units delta (wrapping)
        // circumference: 2096mm
        // Speed = 2096 × 11 × 2048 / 16 = 2,951,168 mm/s
        let speed = wheel_speed_mm_s(250, 5, 65530, 10, 2096);
        assert_eq!(speed, Some(2_951_168));
    }
}
