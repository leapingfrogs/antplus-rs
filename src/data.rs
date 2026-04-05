//! Device-specific ANT+ data types and parsers.
//!
//! This module contains data structures and parsing functions for various
//! ANT+ device profiles including power meters, fitness equipment, and
//! heart rate monitors.

/// Power meter data pages
pub mod power_page {
    pub const STANDARD_POWER: u8 = 0x10; // 16
    pub const TORQUE_FREQUENCY: u8 = 0x12; // 18
    pub const CRANK_TORQUE: u8 = 0x11; // 17
}

/// Fitness equipment data pages
pub mod fe_page {
    pub const GENERAL_FE_DATA: u8 = 0x10; // 16
    pub const GENERAL_SETTINGS: u8 = 0x11; // 17
    pub const GENERAL_FE_METABOLIC: u8 = 0x12; // 18
    pub const SPECIFIC_TRAINER_DATA: u8 = 0x19; // 25
    pub const SPECIFIC_BIKE_DATA: u8 = 0x1A; // 26
}

/// Heart rate data pages
pub mod hr_page {
    pub const HR_DATA_PAGE_0: u8 = 0x00;
    pub const HR_DATA_PAGE_1: u8 = 0x01;
    pub const HR_DATA_PAGE_2: u8 = 0x02;
    pub const HR_DATA_PAGE_3: u8 = 0x03;
    pub const HR_DATA_PAGE_4: u8 = 0x04;
}

/// Power meter data (device type 11)
#[derive(Debug, Clone, Default)]
pub struct PowerData {
    /// Instantaneous power in Watts
    pub instantaneous_power: u16,
    /// Cadence in RPM (if available)
    pub cadence: Option<u8>,
    /// Accumulated power (wrapping counter)
    pub accumulated_power: u16,
    /// Update event count (wrapping counter)
    pub update_count: u8,
}

/// Fitness equipment type from page 16
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitnessEquipmentType {
    General,
    Treadmill,
    Elliptical,
    StationaryBike,
    Rower,
    Climber,
    NordicSkier,
    Trainer,
    Unknown(u8),
}

impl FitnessEquipmentType {
    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::General,
            19 => Self::Treadmill,
            20 => Self::Elliptical,
            21 => Self::StationaryBike,
            22 => Self::Rower,
            23 => Self::Climber,
            24 => Self::NordicSkier,
            25 => Self::Trainer,
            other => Self::Unknown(other),
        }
    }
}

/// Fitness equipment data (device type 17)
#[derive(Debug, Clone, Default)]
pub struct FitnessEquipmentData {
    /// Equipment type
    pub equipment_type: Option<FitnessEquipmentType>,
    /// Instantaneous power in Watts
    pub instantaneous_power: Option<u16>,
    /// Cadence in RPM
    pub cadence: Option<u8>,
    /// Speed in 0.001 m/s units (multiply by 0.001 for m/s, by 3.6 for km/h)
    pub speed: Option<u16>,
    /// Distance in meters (accumulated)
    pub distance: Option<u8>,
    /// Heart rate in BPM (from equipment)
    pub heart_rate: Option<u8>,
    /// Elapsed time in 0.25s units
    pub elapsed_time: Option<u8>,
    /// Resistance level (0-200, 0.5% increments)
    pub resistance: Option<u8>,
    /// Accumulated power from Page 0x19 (1W resolution, rolls over at 65536)
    pub accumulated_power: Option<u16>,
    /// Update event count from Page 0x19 or 0x1A (rolls over at 256)
    pub update_event_count: Option<u8>,
    /// Wheel ticks from Page 0x1A (rolls over at 256)
    pub wheel_ticks: Option<u8>,
    /// Accumulated wheel period from Page 0x1A (1/2048s resolution, rolls at 65536)
    pub wheel_period: Option<u16>,
    /// Accumulated torque from Page 0x1A (1/32 Nm resolution, rolls at 65536)
    pub accumulated_torque: Option<u16>,
}

impl Default for FitnessEquipmentType {
    fn default() -> Self {
        Self::Unknown(0)
    }
}

impl FitnessEquipmentData {
    /// Get speed in km/h
    #[must_use]
    pub fn speed_kmh(&self) -> Option<f32> {
        self.speed.map(|s| f32::from(s) * 0.001 * 3.6)
    }
}

/// Heart rate data (device type 120)
#[derive(Debug, Clone, Default)]
pub struct HeartRateData {
    /// Heart rate in BPM
    pub heart_rate: u8,
    /// R-R interval in 1/1024 seconds (if available)
    pub rr_interval: Option<u16>,
    /// Beat count (wrapping counter)
    pub beat_count: u8,
}

/// Union of all device data types
#[derive(Debug, Clone)]
pub enum DeviceData {
    Power(PowerData),
    FitnessEquipment(FitnessEquipmentData),
    HeartRate(HeartRateData),
}

/// Parse a power meter data page
///
/// # Arguments
/// * `page` - The data page number
/// * `data` - The 8-byte payload (excluding channel byte)
#[must_use]
pub fn parse_power_page(page: u8, data: &[u8]) -> Option<PowerData> {
    if data.len() < 8 {
        return None;
    }

    match page {
        power_page::STANDARD_POWER => {
            // Standard Power-Only page (0x10)
            // Byte 0: Data page number (0x10)
            // Byte 1: Update event count
            // Byte 2: Pedal power (0xFF if not used)
            // Byte 3: Instantaneous cadence (0xFF if invalid)
            // Bytes 4-5: Accumulated power (little endian)
            // Bytes 6-7: Instantaneous power (little endian)

            let update_count = data[1];
            let cadence = if data[3] == 0xFF { None } else { Some(data[3]) };
            let accumulated_power = u16::from_le_bytes([data[4], data[5]]);
            let instantaneous_power = u16::from_le_bytes([data[6], data[7]]);

            Some(PowerData {
                instantaneous_power,
                cadence,
                accumulated_power,
                update_count,
            })
        }
        _ => None,
    }
}

/// Parse a fitness equipment data page
///
/// # Arguments
/// * `page` - The data page number
/// * `data` - The 8-byte payload (excluding channel byte)
#[must_use]
pub fn parse_fe_page(page: u8, data: &[u8]) -> Option<FitnessEquipmentData> {
    if data.len() < 8 {
        return None;
    }

    match page {
        fe_page::GENERAL_FE_DATA => {
            // General FE Data page (0x10)
            // Byte 0: Data page number (0x10)
            // Byte 1: Equipment type
            // Byte 2: Elapsed time (0.25s increments)
            // Byte 3: Distance traveled (accumulated meters)
            // Bytes 4-5: Speed (0.001 m/s, little endian)
            // Byte 6: Heart rate (0xFF if invalid)
            // Byte 7: Capabilities + FE state

            let equipment_type = Some(FitnessEquipmentType::from_u8(data[1] & 0x1F));
            let elapsed_time = if data[2] == 0xFF { None } else { Some(data[2]) };
            let distance = if data[3] == 0xFF { None } else { Some(data[3]) };

            let speed_raw = u16::from_le_bytes([data[4], data[5]]);
            let speed = if speed_raw == 0xFFFF {
                None
            } else {
                Some(speed_raw)
            };

            let heart_rate = if data[6] == 0xFF { None } else { Some(data[6]) };

            Some(FitnessEquipmentData {
                equipment_type,
                speed,
                distance,
                heart_rate,
                elapsed_time,
                ..Default::default()
            })
        }
        fe_page::SPECIFIC_TRAINER_DATA => {
            // Specific Trainer/Stationary Bike Data page (0x19)
            // Byte 0: Data page number (0x19)
            // Byte 1: Update event count
            // Byte 2: Instantaneous cadence (0xFF if invalid)
            // Bytes 3-4: Accumulated power (little endian)
            // Bytes 5-6: Instantaneous power (little endian, bits 0-11)
            // Byte 7: Flags + status

            let update_event_count = Some(data[1]);
            let cadence = if data[2] == 0xFF { None } else { Some(data[2]) };
            let accumulated_power = Some(u16::from_le_bytes([data[3], data[4]]));

            // Instantaneous power is in bits 0-11 of bytes 5-6
            let power_raw = u16::from_le_bytes([data[5], data[6]]);
            let instantaneous_power = if power_raw == 0xFFF {
                None
            } else {
                Some(power_raw & 0x0FFF)
            };

            Some(FitnessEquipmentData {
                instantaneous_power,
                cadence,
                accumulated_power,
                update_event_count,
                ..Default::default()
            })
        }
        fe_page::SPECIFIC_BIKE_DATA => {
            // Specific Trainer Torque Data page (0x1A)
            // Byte 0: Data page number (0x1A)
            // Byte 1: Update event count
            // Byte 2: Wheel ticks (wheel revolutions)
            // Bytes 3-4: Wheel period (1/2048s, little endian)
            // Bytes 5-6: Accumulated torque (1/32 Nm, little endian)
            // Byte 7: Capabilities + FE state

            let update_event_count = Some(data[1]);
            let wheel_ticks = Some(data[2]);
            let wheel_period = Some(u16::from_le_bytes([data[3], data[4]]));
            let accumulated_torque = Some(u16::from_le_bytes([data[5], data[6]]));

            Some(FitnessEquipmentData {
                update_event_count,
                wheel_ticks,
                wheel_period,
                accumulated_torque,
                ..Default::default()
            })
        }
        _ => None,
    }
}

/// Parse a heart rate data page
///
/// # Arguments
/// * `page` - The data page number
/// * `data` - The 8-byte payload (excluding channel byte)
#[must_use]
pub fn parse_hr_page(page: u8, data: &[u8]) -> Option<HeartRateData> {
    if data.len() < 8 {
        return None;
    }

    // Heart rate pages 0-4 all have the same format for HR data
    // The page number determines what extra info is in bytes 1-3
    match page {
        hr_page::HR_DATA_PAGE_0
        | hr_page::HR_DATA_PAGE_1
        | hr_page::HR_DATA_PAGE_2
        | hr_page::HR_DATA_PAGE_3
        | hr_page::HR_DATA_PAGE_4 => {
            // Byte 0: Data page number
            // Bytes 1-3: Page-specific data (manufacturer info, serial, etc.)
            // Bytes 4-5: Beat time (1/1024 s)
            // Byte 6: Beat count
            // Byte 7: Computed heart rate (0xFF if invalid)

            let beat_time = u16::from_le_bytes([data[4], data[5]]);
            let beat_count = data[6];
            let heart_rate = data[7];

            // Heart rate of 0 or 0xFF means invalid
            if heart_rate == 0 || heart_rate == 0xFF {
                return None;
            }

            Some(HeartRateData {
                heart_rate,
                rr_interval: Some(beat_time),
                beat_count,
            })
        }
        _ => None,
    }
}

/// Parse device data based on device type
///
/// # Arguments
/// * `device_type_raw` - The raw ANT+ device type byte
/// * `data` - The 8-byte payload (excluding channel byte)
pub fn parse_device_data(device_type_raw: u8, data: &[u8]) -> Option<DeviceData> {
    if data.is_empty() {
        return None;
    }

    let page = data[0];

    match device_type_raw {
        11 => {
            // Bike Power
            parse_power_page(page, data).map(DeviceData::Power)
        }
        17 => {
            // Fitness Equipment
            parse_fe_page(page, data).map(DeviceData::FitnessEquipment)
        }
        120 => {
            // Heart Rate
            // HR pages use bottom 7 bits for page number (bit 7 is toggle bit)
            let hr_page = page & 0x7F;
            parse_hr_page(hr_page, data).map(DeviceData::HeartRate)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_power_standard() {
        // Standard power page with 250W, 90rpm
        let data = [
            0x10, // Page 16
            0x42, // Update count
            0xFF, // Pedal power unused
            90,   // Cadence
            0x64, 0x00, // Accumulated power: 100
            0xFA, 0x00, // Instantaneous power: 250W
        ];

        let result = parse_power_page(0x10, &data).unwrap();
        assert_eq!(result.instantaneous_power, 250);
        assert_eq!(result.cadence, Some(90));
        assert_eq!(result.update_count, 0x42);
    }

    #[test]
    fn test_parse_power_no_cadence() {
        let data = [
            0x10, // Page 16
            0x42, // Update count
            0xFF, // Pedal power unused
            0xFF, // Cadence invalid
            0x64, 0x00, // Accumulated power: 100
            0xC8, 0x00, // Instantaneous power: 200W
        ];

        let result = parse_power_page(0x10, &data).unwrap();
        assert_eq!(result.instantaneous_power, 200);
        assert_eq!(result.cadence, None);
    }

    #[test]
    fn test_parse_fe_general() {
        // General FE data with speed
        let data = [
            0x10, // Page 16
            25,   // Equipment type: Trainer
            120,  // Elapsed time: 30s
            50,   // Distance: 50m
            0xE8, 0x03, // Speed: 1000 (= 1 m/s = 3.6 km/h)
            0xFF, // HR invalid
            0x00, // State
        ];

        let result = parse_fe_page(0x10, &data).unwrap();
        assert_eq!(result.equipment_type, Some(FitnessEquipmentType::Trainer));
        assert_eq!(result.speed, Some(1000));
        assert!((result.speed_kmh().unwrap() - 3.6).abs() < 0.01);
        assert_eq!(result.heart_rate, None);
    }

    #[test]
    fn test_parse_hr() {
        let data = [
            0x00, // Page 0
            0x00, 0x00, 0x00, // Page-specific
            0x00, 0x04, // Beat time
            0x50, // Beat count
            142,  // Heart rate
        ];

        let result = parse_hr_page(0x00, &data).unwrap();
        assert_eq!(result.heart_rate, 142);
    }

    #[test]
    fn test_parse_fe_trainer_data() {
        // Page 0x19 with power data
        let data = [
            0x19, // Page 25
            0x42, // Update event count
            90,   // Cadence
            0xC8, 0x00, // Accumulated power: 200W
            0xFA, 0x00, // Instantaneous power: 250W (12-bit)
            0x00, // Flags
        ];

        let result = parse_fe_page(0x19, &data).unwrap();
        assert_eq!(result.update_event_count, Some(0x42));
        assert_eq!(result.accumulated_power, Some(200));
        assert_eq!(result.instantaneous_power, Some(250));
        assert_eq!(result.cadence, Some(90));
    }

    #[test]
    fn test_parse_fe_torque_data() {
        // Page 0x1A with torque data
        let data = [
            0x1A, // Page 26
            0x10, // Update event count: 16
            0x08, // Wheel ticks: 8 revolutions
            0x00, 0x10, // Wheel period: 4096 (2 seconds at 1/2048s)
            0x00, 0x04, // Accumulated torque: 1024 (32 Nm at 1/32 Nm)
            0x00, // Flags
        ];

        let result = parse_fe_page(0x1A, &data).unwrap();
        assert_eq!(result.update_event_count, Some(0x10));
        assert_eq!(result.wheel_ticks, Some(8));
        assert_eq!(result.wheel_period, Some(4096));
        assert_eq!(result.accumulated_torque, Some(1024));
    }

    // --- parse_device_data dispatch ---

    #[test]
    fn test_parse_device_data_power() {
        let data = [0x10, 0x42, 0xFF, 90, 0x64, 0x00, 0xFA, 0x00];
        let result = parse_device_data(11, &data);
        assert!(matches!(result, Some(DeviceData::Power(_))));
    }

    #[test]
    fn test_parse_device_data_fe() {
        let data = [0x10, 25, 120, 50, 0xE8, 0x03, 0xFF, 0x00];
        let result = parse_device_data(17, &data);
        assert!(matches!(result, Some(DeviceData::FitnessEquipment(_))));
    }

    #[test]
    fn test_parse_device_data_hr() {
        let data = [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x50, 142];
        let result = parse_device_data(120, &data);
        assert!(matches!(result, Some(DeviceData::HeartRate(_))));
    }

    #[test]
    fn test_parse_device_data_hr_with_toggle_bit() {
        // HR page with toggle bit set (bit 7) -- should mask to get page 0
        let data = [
            0x80, // Page 0 with toggle bit set
            0x00, 0x00, 0x00, 0x00, 0x04, 0x50, 142,
        ];
        let result = parse_device_data(120, &data);
        assert!(matches!(result, Some(DeviceData::HeartRate(_))));
    }

    #[test]
    fn test_parse_device_data_unknown_type() {
        let data = [0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert!(parse_device_data(99, &data).is_none());
    }

    #[test]
    fn test_parse_device_data_empty() {
        assert!(parse_device_data(11, &[]).is_none());
    }

    // --- Short data edge cases ---

    #[test]
    fn test_parse_power_page_too_short() {
        assert!(parse_power_page(0x10, &[0x10, 0x42, 0xFF]).is_none());
    }

    #[test]
    fn test_parse_fe_page_too_short() {
        assert!(parse_fe_page(0x10, &[0x10, 25, 120]).is_none());
    }

    #[test]
    fn test_parse_hr_page_too_short() {
        assert!(parse_hr_page(0x00, &[0x00, 0x00]).is_none());
    }

    // --- Unknown page numbers ---

    #[test]
    fn test_parse_power_page_unknown() {
        let data = [0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert!(parse_power_page(0xFF, &data).is_none());
    }

    #[test]
    fn test_parse_fe_page_unknown() {
        let data = [0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert!(parse_fe_page(0xFF, &data).is_none());
    }

    #[test]
    fn test_parse_hr_page_unknown() {
        let data = [0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert!(parse_hr_page(0xFF, &data).is_none());
    }

    // --- HR invalid values ---

    #[test]
    fn test_parse_hr_invalid_0xff() {
        let data = [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x50, 0xFF];
        assert!(parse_hr_page(0x00, &data).is_none());
    }

    #[test]
    fn test_parse_hr_invalid_zero() {
        let data = [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x50, 0x00];
        assert!(parse_hr_page(0x00, &data).is_none());
    }

    #[test]
    fn test_parse_hr_all_pages() {
        // Pages 0-4 all use the same parsing logic
        for page in 0..=4 {
            let data = [page, 0x00, 0x00, 0x00, 0x00, 0x04, 0x50, 75];
            let result = parse_hr_page(page, &data).unwrap();
            assert_eq!(result.heart_rate, 75);
        }
    }

    // --- FE General page with invalid values ---

    #[test]
    fn test_parse_fe_general_invalid_speed() {
        let data = [
            0x10, 25, 120, 50, 0xFF, 0xFF, // Invalid speed
            0xFF, 0x00,
        ];
        let result = parse_fe_page(0x10, &data).unwrap();
        assert_eq!(result.speed, None);
    }

    #[test]
    fn test_parse_fe_general_with_heart_rate() {
        let data = [
            0x10, 25, 0xFF, 0xFF, 0xE8, 0x03, // Speed: 1000
            130,  // HR: 130 bpm
            0x00,
        ];
        let result = parse_fe_page(0x10, &data).unwrap();
        assert_eq!(result.heart_rate, Some(130));
        assert_eq!(result.elapsed_time, None); // 0xFF
        assert_eq!(result.distance, None); // 0xFF
    }

    // --- FE Trainer page 0x19 with invalid power ---

    #[test]
    fn test_parse_fe_trainer_invalid_power() {
        let data = [
            0x19, 0x42, 90, 0xC8, 0x00, // Accumulated power
            0xFF, 0x0F, // Invalid instantaneous power (0xFFF)
            0x00,
        ];
        let result = parse_fe_page(0x19, &data).unwrap();
        assert_eq!(result.instantaneous_power, None);
    }

    #[test]
    fn test_parse_fe_trainer_no_cadence() {
        let data = [
            0x19, 0x42, 0xFF, // Cadence invalid
            0xC8, 0x00, 0xFA, 0x00, 0x00,
        ];
        let result = parse_fe_page(0x19, &data).unwrap();
        assert_eq!(result.cadence, None);
    }

    // --- FitnessEquipmentType ---

    #[test]
    fn test_fe_type_from_u8() {
        assert_eq!(
            FitnessEquipmentType::from_u8(0),
            FitnessEquipmentType::General
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(19),
            FitnessEquipmentType::Treadmill
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(20),
            FitnessEquipmentType::Elliptical
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(21),
            FitnessEquipmentType::StationaryBike
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(22),
            FitnessEquipmentType::Rower
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(23),
            FitnessEquipmentType::Climber
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(24),
            FitnessEquipmentType::NordicSkier
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(25),
            FitnessEquipmentType::Trainer
        );
        assert_eq!(
            FitnessEquipmentType::from_u8(99),
            FitnessEquipmentType::Unknown(99)
        );
    }

    #[test]
    fn test_fe_type_default() {
        assert_eq!(
            FitnessEquipmentType::default(),
            FitnessEquipmentType::Unknown(0)
        );
    }

    // --- speed_kmh ---

    #[test]
    fn test_speed_kmh_some() {
        let data = FitnessEquipmentData {
            speed: Some(5000),
            ..Default::default()
        };
        // 5000 * 0.001 * 3.6 = 18.0 km/h
        assert!((data.speed_kmh().unwrap() - 18.0).abs() < 0.01);
    }

    #[test]
    fn test_speed_kmh_none() {
        let data = FitnessEquipmentData::default();
        assert!(data.speed_kmh().is_none());
    }

    #[test]
    fn test_speed_kmh_zero() {
        let data = FitnessEquipmentData {
            speed: Some(0),
            ..Default::default()
        };
        assert!((data.speed_kmh().unwrap()).abs() < 0.01);
    }

    #[test]
    fn test_parse_fe_general_equipment_type_mask() {
        // Equipment type byte uses only lower 5 bits (& 0x1F)
        // 0b11011001 = 0xD9, lower 5 bits = 0b11001 = 25 = Trainer
        let data = [0x10, 0xD9, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
        let result = parse_fe_page(0x10, &data).unwrap();
        assert_eq!(result.equipment_type, Some(FitnessEquipmentType::Trainer));
    }

    #[test]
    fn test_parse_fe_trainer_power_12bit_mask() {
        // Upper 4 bits of power should be masked off by & 0x0FFF
        let data = [
            0x19, 0x01, 0xFF, 0x00, 0x00, 0xC8, 0xF0, // raw: 0xF0C8, masked to 0x0C8 = 200
            0x00,
        ];
        let result = parse_fe_page(0x19, &data).unwrap();
        assert_eq!(result.instantaneous_power, Some(0x0C8));
    }

    #[test]
    fn test_parse_power_accumulated_power_field() {
        let data = [
            0x10, 0x01, 0xFF, 0xFF, 0x39, 0x30, // accumulated: 0x3039 = 12345
            0x00, 0x00,
        ];
        let result = parse_power_page(0x10, &data).unwrap();
        assert_eq!(result.accumulated_power, 12345);
    }

    #[test]
    fn test_parse_fe_general_all_valid() {
        let data = [
            0x10, 21,  // StationaryBike
            100, // elapsed time
            200, // distance
            0xD0, 0x07, // Speed: 2000
            130,  // heart rate
            0x00,
        ];
        let result = parse_fe_page(0x10, &data).unwrap();
        assert_eq!(
            result.equipment_type,
            Some(FitnessEquipmentType::StationaryBike)
        );
        assert_eq!(result.elapsed_time, Some(100));
        assert_eq!(result.distance, Some(200));
        assert_eq!(result.speed, Some(2000));
        assert_eq!(result.heart_rate, Some(130));
    }

    #[test]
    fn test_parse_device_data_power_unsupported_page() {
        // Power device type (11) with unsupported page number
        let data = [0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert!(parse_device_data(11, &data).is_none());
    }

    #[test]
    fn test_parse_hr_rr_interval_and_beat_count() {
        let data = [
            0x00, 0x00, 0x00, 0x00, 0x00,
            0x08, // Beat time: 0x0800 = 2048 (2 seconds at 1/1024s)
            42,   // Beat count
            72,   // HR
        ];
        let result = parse_hr_page(0x00, &data).unwrap();
        assert_eq!(result.heart_rate, 72);
        assert_eq!(result.rr_interval, Some(0x0800));
        assert_eq!(result.beat_count, 42);
    }
}
