//! FE-C (Fitness Equipment Control) support for ANT+ trainers.
//!
//! This module provides control page builders for sending commands to
//! controllable fitness equipment, including ERG mode (target power)
//! and simulation mode (grade/wind resistance).

/// Physical rider and bike parameters used to build FE-C control pages for
/// simulation mode.
///
/// Simulation mode on an ANT+ trainer needs to know enough about the rider
/// and bike to compute the resistance it should apply for a given grade and
/// wind speed. This struct bundles the five values the relevant pages
/// consume:
///
/// - rider weight (page 55, *User Configuration*)
/// - bike weight (page 55)
/// - wheel diameter (page 55)
/// - aerodynamic drag coefficient (page 50, *Wind Resistance*)
/// - rolling resistance coefficient (page 51, *Track Resistance*)
///
/// The [`Default`] impl returns values reasonable for an average adult on a
/// modern road bike. Callers that want to surface these values in their own
/// settings/UI should keep their own representation and build a
/// `UserConfiguration` on demand when calling into this crate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UserConfiguration {
    /// Rider weight in kilograms.
    pub user_weight_kg: f32,
    /// Bike weight in kilograms (clamped to 0–50 kg by the FE-C page format).
    pub bike_weight_kg: f32,
    /// Wheel diameter in metres (typically 0.65–0.75 for road bikes).
    pub wheel_diameter_m: f32,
    /// Aerodynamic drag coefficient (Cd·A), in kg/m.
    pub wind_resistance_coefficient: f32,
    /// Rolling resistance coefficient (Crr, dimensionless).
    pub rolling_resistance_coefficient: f32,
}

impl Default for UserConfiguration {
    fn default() -> Self {
        Self {
            user_weight_kg: 75.0,
            bike_weight_kg: 10.0,
            wheel_diameter_m: 0.70,
            wind_resistance_coefficient: 0.51,
            rolling_resistance_coefficient: 0.004,
        }
    }
}

/// FE-C Control Data Page numbers
pub mod control_page {
    /// Basic Resistance (0-100%)
    pub const BASIC_RESISTANCE: u8 = 0x30; // 48
    /// Target Power (ERG mode)
    pub const TARGET_POWER: u8 = 0x31; // 49
    /// Wind Resistance parameters
    pub const WIND_RESISTANCE: u8 = 0x32; // 50
    /// Track Resistance (grade/slope)
    pub const TRACK_RESISTANCE: u8 = 0x33; // 51
    /// FE Capabilities response page
    pub const FE_CAPABILITIES: u8 = 0x36; // 54
    /// User Configuration
    pub const USER_CONFIGURATION: u8 = 0x37; // 55
}

/// Training mode for controllable fitness equipment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TrainingMode {
    /// No control - passive monitoring only
    #[default]
    None,
    /// Basic resistance mode (0-100%)
    BasicResistance {
        /// Resistance level as percentage (0.0 to 100.0)
        resistance_percent: f32,
    },
    /// ERG mode - trainer adjusts resistance to maintain constant power
    TargetPower {
        /// Target power in watts (0-4000)
        power_watts: u16,
    },
    /// Simulation mode - trainer adjusts resistance based on virtual terrain
    Simulation {
        /// Grade/slope percentage (-200.0 to +200.0)
        grade_percent: f32,
        /// Wind speed in km/h (-127 to +127, positive = headwind)
        wind_speed_kmh: i8,
    },
}

impl TrainingMode {
    /// Get a display string for the current mode.
    #[must_use]
    pub fn display(&self) -> String {
        match self {
            Self::None => "Off".to_string(),
            Self::BasicResistance { resistance_percent } => {
                format!("Resistance {resistance_percent:.1}%")
            }
            Self::TargetPower { power_watts } => format!("ERG @ {power_watts}W"),
            Self::Simulation {
                grade_percent,
                wind_speed_kmh,
            } => {
                if *wind_speed_kmh != 0 {
                    format!("SIM {grade_percent:.1}% grade, {wind_speed_kmh}km/h wind")
                } else {
                    format!("SIM {grade_percent:.1}% grade")
                }
            }
        }
    }
}

/// FE Capabilities parsed from page 54 response.
#[derive(Debug, Clone, Default)]
pub struct FECapabilities {
    /// Supports basic resistance mode (page 48)
    pub supports_basic_resistance: bool,
    /// Supports target power / ERG mode (page 49)
    pub supports_target_power: bool,
    /// Supports simulation mode (pages 50, 51)
    pub supports_simulation: bool,
    /// Maximum resistance in Newtons (if reported)
    pub max_resistance_newtons: Option<u16>,
}

/// Control page builders for FE-C commands.
///
/// All pages are 8 bytes and sent as acknowledged data messages.
pub mod page {
    use super::{UserConfiguration, control_page};

    /// Build a Basic Resistance control page (page 48).
    ///
    /// # Arguments
    /// * `resistance_percent` - Total resistance 0-100% (in 0.5% units internally)
    #[must_use]
    pub fn basic_resistance(resistance_percent: f32) -> [u8; 8] {
        let resistance_percent = resistance_percent.clamp(0.0, 100.0);
        // Resolution: 0.5%, so multiply by 2
        let resistance_value = (resistance_percent * 2.0) as u8;

        [
            control_page::BASIC_RESISTANCE, // Page 48
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            resistance_value,               // Total resistance (0-200 = 0-100%)
        ]
    }

    /// Build a Target Power control page (page 49) for ERG mode.
    ///
    /// # Arguments
    /// * `power_watts` - Target power in watts (0-4000)
    #[must_use]
    pub fn target_power(power_watts: u16) -> [u8; 8] {
        let power_watts = power_watts.min(4000);
        // Resolution: 0.25W, so multiply by 4
        let power_value = (u32::from(power_watts) * 4) as u16;
        let power_bytes = power_value.to_le_bytes();

        [
            control_page::TARGET_POWER, // Page 49
            0xFF,                       // Reserved
            0xFF,                       // Reserved
            0xFF,                       // Reserved
            0xFF,                       // Reserved
            0xFF,                       // Reserved
            power_bytes[0],             // Target power LSB
            power_bytes[1],             // Target power MSB
        ]
    }

    /// Build a Wind Resistance control page (page 50).
    ///
    /// # Arguments
    /// * `coefficient` - Wind resistance coefficient in kg/m (0xFF uses default 0.51)
    /// * `wind_speed_kmh` - Wind speed in km/h (-127 to +127, positive = headwind)
    /// * `drafting_factor` - Drafting factor (1.0 = no drafting, 0xFF uses default 1.0)
    #[must_use]
    pub fn wind_resistance(coefficient: f32, wind_speed_kmh: i8, drafting_factor: f32) -> [u8; 8] {
        // Coefficient: value * 100 (0xFF = default 0.51)
        let coeff_value = if coefficient <= 0.0 {
            0xFF
        } else {
            (coefficient * 100.0).round() as u8
        };

        // Wind speed: speed + 127 (0xFF = default 0)
        let wind_value = if wind_speed_kmh == 0 {
            0xFF // Use default
        } else {
            (i16::from(wind_speed_kmh) + 127) as u8
        };

        // Drafting factor: value * 100 (0xFF = default 1.0)
        let draft_value = if (drafting_factor - 1.0).abs() < 0.001 {
            0xFF // Use default
        } else {
            (drafting_factor * 100.0).round() as u8
        };

        [
            control_page::WIND_RESISTANCE, // Page 50
            0xFF,                          // Reserved
            0xFF,                          // Reserved
            0xFF,                          // Reserved
            0xFF,                          // Reserved
            coeff_value,                   // Wind resistance coefficient
            wind_value,                    // Wind speed
            draft_value,                   // Drafting factor
        ]
    }

    /// Build a Track Resistance control page (page 51).
    ///
    /// # Arguments
    /// * `grade_percent` - Grade/slope percentage (-200.0 to +200.0)
    /// * `rolling_resistance` - Rolling resistance coefficient (0xFF uses default 0.004)
    #[must_use]
    pub fn track_resistance(grade_percent: f32, rolling_resistance: f32) -> [u8; 8] {
        let grade_percent = grade_percent.clamp(-200.0, 200.0);
        // Grade: (grade + 200) * 100, little endian (0xFFFF = default 0%)
        let grade_value = ((grade_percent + 200.0) * 100.0).round() as u16;
        let grade_bytes = grade_value.to_le_bytes();

        // Rolling resistance: coefficient / 0.00005 (0xFF = default 0.004)
        let rolling_value = if rolling_resistance <= 0.0 {
            0xFF
        } else {
            (rolling_resistance / 0.00005).round() as u8
        };

        [
            control_page::TRACK_RESISTANCE, // Page 51
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            grade_bytes[0],                 // Grade LSB
            grade_bytes[1],                 // Grade MSB
            rolling_value,                  // Rolling resistance coefficient
        ]
    }

    /// Build a User Configuration page (page 55).
    ///
    /// # Arguments
    /// * `config` - Rider/bike parameters (weight and wheel diameter)
    #[must_use]
    pub fn user_configuration(config: &UserConfiguration) -> [u8; 8] {
        // User weight: weight_kg * 100, little endian (0xFFFF = invalid)
        let user_weight_value = (config.user_weight_kg * 100.0).round() as u16;
        let user_weight_bytes = user_weight_value.to_le_bytes();

        // Wheel diameter: diameter_m * 100 (0xFF = invalid)
        // Note: This is the base diameter, offset is stored separately
        let wheel_base = (config.wheel_diameter_m * 100.0).round() as u8;

        // Bike weight: weight_kg * 20 (max 50kg), stored in bits 4-7 of byte 4 and byte 5
        // This is a 12-bit value split across two bytes
        let bike_weight_value = ((config.bike_weight_kg.min(50.0)) * 20.0).round() as u16;
        let bike_weight_lo = ((bike_weight_value & 0x0F) << 4) as u8; // Lower 4 bits go in upper nibble of byte 4
        let bike_weight_hi = ((bike_weight_value >> 4) & 0xFF) as u8; // Upper 8 bits in byte 5

        // Wheel diameter offset: 0-9mm, stored in lower nibble of byte 4 (0xF = invalid)
        // For simplicity, we use 0 offset (0xF would mean invalid)
        let wheel_offset = 0x0F; // Invalid/not used

        [
            control_page::USER_CONFIGURATION, // Page 55
            user_weight_bytes[0],             // User weight LSB
            user_weight_bytes[1],             // User weight MSB
            0xFF,                             // Reserved
            bike_weight_lo | wheel_offset,    // Bike weight (bits 4-7) + wheel offset (bits 0-3)
            bike_weight_hi,                   // Bike weight (bits 0-7 of upper byte)
            wheel_base,                       // Wheel diameter
            0x00,                             // Gear ratio (0x00 = invalid/not used)
        ]
    }

    /// Build a Request Data Page message (common page 70) to request FE capabilities.
    #[must_use]
    pub fn request_capabilities() -> [u8; 8] {
        [
            0x46,                          // Common page 70 (Request Data Page)
            0xFF,                          // Reserved
            0xFF,                          // Reserved
            0xFF,                          // Descriptor byte 1
            0xFF,                          // Descriptor byte 2
            0x01,                          // Requested transmission response: send once
            control_page::FE_CAPABILITIES, // Request page 54
            0x01,                          // Command type: Request Data Page
        ]
    }
}

/// Parse FE capabilities from page 54 response.
///
/// # Arguments
/// * `data` - 8-byte payload from page 54
#[must_use]
pub fn parse_capabilities(data: &[u8]) -> Option<FECapabilities> {
    if data.len() < 8 || data[0] != control_page::FE_CAPABILITIES {
        return None;
    }

    // Byte 5: Supported modes (bit flags)
    // Bit 0: Basic Resistance
    // Bit 1: Target Power
    // Bit 2: Simulation
    let supported_modes = data[5];

    // Bytes 6-7: Maximum resistance in Newtons (little endian, 0xFFFF = invalid)
    let max_resistance_raw = u16::from_le_bytes([data[6], data[7]]);
    let max_resistance = if max_resistance_raw == 0xFFFF {
        None
    } else {
        Some(max_resistance_raw)
    };

    Some(FECapabilities {
        supports_basic_resistance: (supported_modes & 0x01) != 0,
        supports_target_power: (supported_modes & 0x02) != 0,
        supports_simulation: (supported_modes & 0x04) != 0,
        max_resistance_newtons: max_resistance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic_resistance_page() {
        let data = page::basic_resistance(50.0);
        assert_eq!(data[0], 0x30); // Page 48
        assert_eq!(data[7], 100); // 50% * 2 = 100
    }

    #[test]
    fn test_target_power_page() {
        let data = page::target_power(200);
        assert_eq!(data[0], 0x31); // Page 49
        // 200W * 4 = 800 = 0x0320
        assert_eq!(data[6], 0x20);
        assert_eq!(data[7], 0x03);
    }

    #[test]
    fn test_track_resistance_flat() {
        let data = page::track_resistance(0.0, 0.004);
        assert_eq!(data[0], 0x33); // Page 51
        // 0% grade: (0 + 200) * 100 = 20000 = 0x4E20
        assert_eq!(data[5], 0x20);
        assert_eq!(data[6], 0x4E);
    }

    #[test]
    fn test_track_resistance_uphill() {
        let data = page::track_resistance(5.0, 0.004);
        assert_eq!(data[0], 0x33); // Page 51
        // 5% grade: (5 + 200) * 100 = 20500 = 0x5014
        assert_eq!(data[5], 0x14);
        assert_eq!(data[6], 0x50);
    }

    #[test]
    fn test_track_resistance_downhill() {
        let data = page::track_resistance(-3.0, 0.004);
        assert_eq!(data[0], 0x33); // Page 51
        // -3% grade: (-3 + 200) * 100 = 19700 = 0x4CF4
        assert_eq!(data[5], 0xF4);
        assert_eq!(data[6], 0x4C);
    }

    #[test]
    fn test_user_configuration_defaults() {
        let config = UserConfiguration::default();
        let data = page::user_configuration(&config);
        assert_eq!(data[0], 0x37); // Page 55
        // User weight: 75kg * 100 = 7500 = 0x1D4C
        assert_eq!(data[1], 0x4C);
        assert_eq!(data[2], 0x1D);
        // Wheel diameter: 0.70m * 100 = 70
        assert_eq!(data[6], 70);
    }

    #[test]
    fn test_training_mode_display() {
        assert_eq!(TrainingMode::None.display(), "Off");
        assert_eq!(
            TrainingMode::TargetPower { power_watts: 200 }.display(),
            "ERG @ 200W"
        );
        assert_eq!(
            TrainingMode::Simulation {
                grade_percent: 5.0,
                wind_speed_kmh: 0
            }
            .display(),
            "SIM 5.0% grade"
        );
    }
}
