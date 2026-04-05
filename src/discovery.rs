use std::collections::HashMap;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use crate::channel::{ANT_PLUS_RF_FREQUENCY, ChannelType};
use crate::error::{AntError, ResponseCode, Result};
use crate::message::{AntMessage, MessageId};
use crate::usb::AntDevice;

/// ANT+ Common Data Page numbers
pub mod common_page {
    /// Request Data Page (sent to request specific pages)
    pub const REQUEST_DATA_PAGE: u8 = 0x46; // 70
    /// Manufacturer's Identification
    pub const MANUFACTURER_ID: u8 = 0x50; // 80
    /// Product Information
    pub const PRODUCT_INFO: u8 = 0x51; // 81
}

/// Extended message flag bits
mod ext_flag {
    pub const CHANNEL_ID: u8 = 0x80;
    pub const RSSI: u8 = 0x40;
    #[allow(dead_code)]
    pub const TIMESTAMP: u8 = 0x20;
}

/// Unique identifier for an ANT+ device profile
/// Note: A single physical device may have multiple profiles (e.g., Power Meter + Fitness Equipment)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceId {
    pub device_number: u16,
    pub device_type: u8,
    pub transmission_type: u8,
}

impl std::fmt::Display for DeviceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.device_number, self.transmission_type)
    }
}

/// Known ANT+ device types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceType {
    HeartRate,
    BikePower,
    BikeSpeedCadence,
    BikeCadence,
    BikeSpeed,
    FitnessEquipment,
    Unknown(u8),
}

impl DeviceType {
    #[must_use]
    pub fn from_u8(value: u8) -> Self {
        match value {
            120 => Self::HeartRate,
            11 => Self::BikePower,
            121 => Self::BikeSpeedCadence,
            122 => Self::BikeCadence,
            123 => Self::BikeSpeed,
            17 => Self::FitnessEquipment,
            other => Self::Unknown(other),
        }
    }

    #[must_use]
    pub fn as_u8(&self) -> u8 {
        match self {
            Self::HeartRate => 120,
            Self::BikePower => 11,
            Self::BikeSpeedCadence => 121,
            Self::BikeCadence => 122,
            Self::BikeSpeed => 123,
            Self::FitnessEquipment => 17,
            Self::Unknown(v) => *v,
        }
    }

    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::HeartRate => "Heart Rate",
            Self::BikePower => "Power Meter",
            Self::BikeSpeedCadence => "Speed/Cadence",
            Self::BikeCadence => "Cadence",
            Self::BikeSpeed => "Speed",
            Self::FitnessEquipment => "Fitness Equipment",
            Self::Unknown(_) => "Unknown",
        }
    }

    /// Get the channel period for this device type (32768 / Hz)
    #[must_use]
    pub fn period(&self) -> u16 {
        match self {
            Self::HeartRate => 8070,                           // 4.06 Hz
            Self::BikePower => 8182,                           // 4.00 Hz
            Self::BikeSpeedCadence => 8086,                    // 4.05 Hz
            Self::BikeCadence => 8102,                         // 4.04 Hz
            Self::BikeSpeed => 8118,                           // 4.04 Hz
            Self::FitnessEquipment | Self::Unknown(_) => 8192, // 4.00 Hz
        }
    }

    /// Standard device types to scan for
    #[must_use]
    pub fn standard_types() -> &'static [DeviceType] {
        &[
            DeviceType::HeartRate,
            DeviceType::BikePower,
            DeviceType::BikeSpeedCadence,
            DeviceType::FitnessEquipment,
        ]
    }
}

/// Known ANT+ manufacturers (subset of official registry)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manufacturer(pub u16);

impl Manufacturer {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self.0 {
            1 => "Garmin",
            2 => "Garmin FR405 ANTFS",
            3 => "Zephyr",
            4 => "Dayton",
            5 => "IDT",
            6 => "SRM",
            7 => "Quarq",
            8 => "iBike",
            9 => "Saris",
            10 => "Spark HK",
            11 => "Tanita",
            12 => "Echowell",
            13 => "Dynastream OEM",
            14 => "Nautilus",
            15 => "Dynastream",
            16 => "Timex",
            17 => "Metrigear",
            18 => "Xelic",
            19 => "Beurer",
            20 => "Cardiosport",
            21 => "A&D",
            22 => "HMM",
            23 => "Suunto",
            24 => "Thita Elektronik",
            25 => "GPULSE",
            26 => "Clean Mobile",
            27 => "Pedal Brain",
            28 => "Peaksware",
            29 => "Saxonar",
            30 => "Lemond Fitness",
            31 => "Dexcom",
            32 => "Wahoo Fitness",
            33 => "Octane Fitness",
            34 => "Archinoetics",
            35 => "The Hurt Box",
            36 => "Citizen Systems",
            37 => "Magellan",
            38 => "Osynce",
            39 => "Holux",
            40 => "Concept2",
            41 => "Shimano",
            42 => "One Giant Leap",
            43 => "Ace Sensor",
            44 => "Brim Brothers",
            45 => "Xplova",
            46 => "Perception Digital",
            47 => "BF1 Systems",
            48 => "Pioneer",
            49 => "Spantec",
            50 => "Metalogics",
            51 => "4iiiis",
            52 => "Seiko Epson",
            53 => "Seiko Epson OEM",
            54 => "iFor Powell",
            55 => "Maxwell Guider",
            56 => "Star Trac",
            57 => "Breakaway",
            58 => "Alatech",
            59 => "MioPulse",
            60 => "Rotor",
            61 => "Geonaute",
            62 => "ID Bike",
            63 => "Specialized",
            64 => "WTek",
            65 => "Physical Enterprises",
            66 => "North Pole Engineering",
            67 => "BKOOL",
            68 => "Cateye",
            69 => "Stages Cycling",
            70 => "Sigmasport",
            71 => "TomTom",
            72 => "Peripedal",
            73 => "Wattbike",
            74 => "Moxy",
            75 => "Ciclosport",
            76 => "Powerbahn",
            77 => "Acorn Projects",
            78 => "Lifebeam",
            79 => "Bontrager",
            80 => "Wellgo",
            81 => "Scosche",
            82 => "Magura",
            83 => "Woodway",
            84 => "Elite",
            85 => "Nielsen Kellerman",
            86 => "DK City",
            87 => "Tacx",
            88 => "Direction Technology",
            89 => "Magtonic",
            90 => "1 Partner",
            91 => "Inside Ride",
            92 => "Sound of Motion",
            93 => "Stryd",
            94 => "ICG",
            95 => "Mi Pulse",
            96 => "BSX Athletics",
            97 => "Look",
            98 => "Campagnolo",
            99 => "Body Bike Smart",
            100 => "Praxisworks",
            101 => "Limits Technology",
            102 => "TopAction Technology",
            103 => "Cosinuss",
            104 => "Fitcare",
            105 => "Magene",
            106 => "Giant",
            107 => "Tigrasport",
            108 => "Salutron",
            109 => "Technogym",
            110 => "Bryton",
            111 => "Latitude Limited",
            112 => "Soaring Technology",
            113 => "Igpsport",
            114 => "Thinkrider",
            115 => "Gopher Sport",
            116 => "Waterrower",
            117 => "Orangetheory",
            118 => "Inpeak",
            119 => "Kinetic",
            120 => "Johnson Health Tech",
            121 => "Polar",
            122 => "Seesense",
            123 => "NCI Technology",
            124 => "Iqsquare",
            125 => "Leomo",
            126 => "iFit",
            127 => "Coros",
            128 => "Lezyne",
            129 => "Hammerhead",
            130 => "Sena",
            131 => "Zwift",
            132 => "Watteam",
            133 => "Recon",
            134 => "Favero",
            135 => "Dynovelo",
            255 => "Development",
            _ => "Unknown",
        }
    }
}

/// Product information from common page 81
#[derive(Debug, Clone, Default)]
pub struct ProductInfo {
    pub manufacturer: Option<Manufacturer>,
    pub hardware_revision: Option<u8>,
    pub software_revision: Option<u16>,
    pub model_number: Option<u16>,
    pub serial_number: Option<u32>,
}

impl ProductInfo {
    /// Get a display name for the device
    #[must_use]
    pub fn display_name(&self) -> String {
        let mfr = self.manufacturer.map_or("Unknown", |m| m.name());

        if let Some(model) = self.model_number
            && model > 0
        {
            return format!("{mfr} #{model}");
        }
        mfr.to_string()
    }
}

/// Information about a discovered ANT+ device
#[derive(Debug, Clone)]
pub struct DiscoveredDevice {
    pub id: DeviceId,
    pub device_type: DeviceType,
    pub channel: u8,
    pub first_seen: Instant,
    pub last_seen: Instant,
    pub rssi: Option<i8>,
    pub product_info: ProductInfo,
}

impl DiscoveredDevice {
    fn new(id: DeviceId, device_type: DeviceType, channel: u8) -> Self {
        let now = Instant::now();
        Self {
            id,
            device_type,
            channel,
            first_seen: now,
            last_seen: now,
            rssi: None,
            product_info: ProductInfo::default(),
        }
    }

    /// Get a display name for this device
    #[must_use]
    pub fn display_name(&self) -> String {
        let type_name = self.device_type.name();
        let product_name = self.product_info.display_name();

        if product_name == "Unknown" {
            format!("{} [{}]", type_name, self.id)
        } else {
            format!("{product_name} ({type_name})")
        }
    }
}

/// Events emitted during device discovery
#[derive(Debug, Clone)]
pub enum DiscoveryEvent {
    /// A new device was found
    DeviceFound(DiscoveredDevice),
    /// Device was seen again (update)
    DeviceUpdated(DiscoveredDevice),
    /// A channel's search timed out
    SearchTimeout {
        channel: u8,
        device_type: DeviceType,
    },
    /// Discovery was stopped
    Stopped,
}

/// Configuration for discovery.
///
/// The `network_key` is required and must be supplied by the caller —
/// see [`DiscoveryConfig::new`] and the crate-level README for details on
/// how to obtain one from the ANT+ Alliance. There is intentionally no
/// `Default` impl, because there is no safe default value for the key.
#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    /// ANT+ network key (8 bytes). Obtain from thisisant.com by registering
    /// as an ANT+ Adopter — the licence agreement forbids this crate from
    /// shipping the value itself.
    pub network_key: [u8; 8],
    /// Device types to scan for
    pub device_types: Vec<DeviceType>,
    /// Search timeout per channel (0 = infinite)
    pub search_timeout: u8,
    /// Whether to automatically request product info from devices
    pub request_product_info: bool,
}

impl DiscoveryConfig {
    /// Create a `DiscoveryConfig` with the given network key and sensible
    /// defaults for the other fields (scan all standard device types, no
    /// search timeout, auto-request product info).
    ///
    /// Override individual fields with Rust's struct update syntax:
    ///
    /// ```ignore
    /// let config = DiscoveryConfig {
    ///     search_timeout: 12,
    ///     ..DiscoveryConfig::new(my_network_key)
    /// };
    /// ```
    #[must_use]
    pub fn new(network_key: [u8; 8]) -> Self {
        Self {
            network_key,
            device_types: DeviceType::standard_types().to_vec(),
            search_timeout: 0, // Infinite - user controls when to stop
            request_product_info: true,
        }
    }
}

/// Manages ANT+ device discovery
pub struct Discovery {
    device: AntDevice,
    config: DiscoveryConfig,
    event_tx: mpsc::Sender<DiscoveryEvent>,
    event_rx: mpsc::Receiver<DiscoveryEvent>,
    discovered: HashMap<DeviceId, DiscoveredDevice>,
    /// Maps channel number to device type
    channel_device_types: HashMap<u8, DeviceType>,
    open_channels: Vec<u8>,
    running: bool,
    /// Queue of (channel, page) requests to send
    pending_requests: Vec<(u8, u8)>,
}

impl Discovery {
    /// Create a new discovery manager, taking ownership of the ANT device
    #[must_use]
    pub fn new(device: AntDevice, config: DiscoveryConfig) -> Self {
        let (event_tx, event_rx) = mpsc::channel(64);
        Self {
            device,
            config,
            event_tx,
            event_rx,
            discovered: HashMap::new(),
            channel_device_types: HashMap::new(),
            open_channels: Vec::new(),
            running: false,
            pending_requests: Vec::new(),
        }
    }

    /// Start scanning for devices
    ///
    /// # Errors
    /// Returns an error if enabling extended messages, setting the network key,
    /// or opening any search channel fails.
    pub async fn start(&mut self) -> Result<()> {
        if self.running {
            return Ok(());
        }

        // Enable extended messages to get device ID in broadcast data
        self.device
            .send(AntMessage::enable_extended_messages(true))
            .await?;
        self.wait_response().await?;

        // Set up network key on network 0 (caller-provided via DiscoveryConfig)
        self.device
            .send(AntMessage::set_network_key(0, self.config.network_key))
            .await?;
        self.wait_response().await?;

        // Open a channel for each device type
        let device_types = self.config.device_types.clone();
        for (idx, device_type) in device_types.iter().enumerate() {
            let channel = idx as u8;
            self.open_search_channel(channel, *device_type).await?;
            self.open_channels.push(channel);
            self.channel_device_types.insert(channel, *device_type);
        }

        self.running = true;
        log::info!(
            "Discovery started with {} channels",
            self.open_channels.len()
        );
        Ok(())
    }

    /// Open a search channel for a specific device type
    async fn open_search_channel(&mut self, channel: u8, device_type: DeviceType) -> Result<()> {
        // Assign channel as slave (receive mode)
        self.device
            .send(AntMessage::assign_channel(
                channel,
                ChannelType::Slave as u8,
                0, // network 0
            ))
            .await?;
        self.wait_response().await?;

        // Set channel ID with wildcards for discovery
        self.device
            .send(AntMessage::set_channel_id(
                channel,
                0,                   // device number: wildcard
                device_type.as_u8(), // device type
                0,                   // transmission type: wildcard
            ))
            .await?;
        self.wait_response().await?;

        // Set channel period
        self.device
            .send(AntMessage::set_channel_period(
                channel,
                device_type.period(),
            ))
            .await?;
        self.wait_response().await?;

        // Set RF frequency
        self.device
            .send(AntMessage::set_rf_frequency(channel, ANT_PLUS_RF_FREQUENCY))
            .await?;
        self.wait_response().await?;

        // Set search timeout
        self.device
            .send(AntMessage::set_search_timeout(
                channel,
                self.config.search_timeout,
            ))
            .await?;
        self.wait_response().await?;

        // Open channel
        self.device.send(AntMessage::open_channel(channel)).await?;
        self.wait_response().await?;

        log::debug!("Search channel {channel} opened for {device_type:?}");
        Ok(())
    }

    /// Wait for a channel response
    async fn wait_response(&mut self) -> Result<()> {
        let timeout = Duration::from_secs(1);
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            match self.device.recv_timeout(Duration::from_millis(100)).await {
                Ok(msg) if msg.msg_id == MessageId::ChannelResponse => {
                    if msg.data.len() >= 3 {
                        let code = msg.data[2];
                        if code == ResponseCode::NoError as u8 {
                            return Ok(());
                        }
                        return Err(AntError::ChannelError(code));
                    }
                }
                Ok(_) | Err(AntError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        Err(AntError::Timeout)
    }

    /// Poll for discovery events. Call this in a loop.
    pub async fn poll(&mut self) -> Option<DiscoveryEvent> {
        // First check if there's a pending event
        if let Ok(event) = self.event_rx.try_recv() {
            return Some(event);
        }

        if !self.running {
            return None;
        }

        // Send any pending page requests (one at a time to avoid flooding)
        if let Some((channel, page)) = self.pending_requests.pop()
            && let Err(e) = self.send_page_request(channel, page).await
        {
            log::debug!("Failed to send page request: {e}");
        }

        // Non-blocking check for device messages — called every frame,
        // so any data will be picked up within one frame (~16ms).
        match self.device.recv_timeout(Duration::from_millis(0)).await {
            Ok(msg) => self.handle_message(&msg),
            Err(AntError::Timeout) => None,
            Err(e) => {
                log::error!("Discovery error: {e}");
                None
            }
        }
    }

    /// Send a request for a specific data page
    async fn send_page_request(&mut self, channel: u8, page: u8) -> Result<()> {
        // Build the Request Data Page message (page 70 / 0x46)
        // Format: [page_num][0x00][0x00][0x00][descriptor_byte_1][descriptor_byte_2][requested_tx][requested_page]
        let data = vec![
            common_page::REQUEST_DATA_PAGE, // Data page 70
            0xFF,                           // Reserved
            0xFF,                           // Reserved
            0xFF,                           // Descriptor byte 1 (not used)
            0xFF,                           // Descriptor byte 2 (not used)
            0x01,                           // Requested transmission response: send once
            page,                           // Requested page number
            0x01,                           // Command type: Request Data Page
        ];

        self.device
            .send(AntMessage::new(MessageId::AcknowledgedData, {
                let mut msg_data = vec![channel];
                msg_data.extend(data);
                msg_data
            }))
            .await
    }

    /// Handle an incoming ANT message
    fn handle_message(&mut self, msg: &AntMessage) -> Option<DiscoveryEvent> {
        match msg.msg_id {
            MessageId::BroadcastData | MessageId::AcknowledgedData => {
                self.handle_broadcast(&msg.data)
            }
            MessageId::ChannelResponse => self.handle_channel_response(&msg.data),
            _ => None,
        }
    }

    /// Handle broadcast data, extracting device info from extended messages
    fn handle_broadcast(&mut self, data: &[u8]) -> Option<DiscoveryEvent> {
        // Minimum: channel (1) + data (8) = 9 bytes
        if data.len() < 9 {
            return None;
        }

        let channel = data[0];
        let payload = &data[1..9]; // 8 bytes of actual data

        // Log raw extended bytes for debugging
        if data.len() > 9 {
            log::trace!(
                "Ch{} extended ({} bytes): {:02X?}",
                channel,
                data.len(),
                &data[9..]
            );
        }

        // Extended message parsing
        // EnableExtendedMessages (0x66) uses legacy format without flag byte:
        //   [channel][8 data][dev_num_lo][dev_num_hi][dev_type][trans_type]
        // Newer lib config mode uses flag byte:
        //   [channel][8 data][flag][channel_id (4)?][rssi (3)?][timestamp (2)?]
        //
        // The flag byte format has flag with bits: 0x80=channel_id, 0x40=rssi, 0x20=timestamp
        // We always try flag format first since it's more structured

        let mut device_id = None;
        let mut rssi = None;

        if data.len() >= 13 {
            let byte9 = data[9];

            // Try to interpret as flag byte format first
            // A valid flag should have at least CHANNEL_ID bit (0x80) set for us to get device info
            if (byte9 & ext_flag::CHANNEL_ID) != 0 {
                // Flag byte format
                let flag = byte9;
                let mut offset = 10;

                if data.len() >= offset + 4 {
                    let device_number = u16::from_le_bytes([data[offset], data[offset + 1]]);
                    let device_type_raw = data[offset + 2];
                    let transmission_type = data[offset + 3];
                    offset += 4;

                    log::trace!(
                        "Flag format: flag=0x{flag:02X}, dev={device_number}, type={device_type_raw}, trans={transmission_type}"
                    );

                    device_id = Some((
                        DeviceId {
                            device_number,
                            device_type: device_type_raw,
                            transmission_type,
                        },
                        DeviceType::from_u8(device_type_raw),
                    ));
                }

                if (flag & ext_flag::RSSI) != 0 && data.len() >= offset + 3 {
                    rssi = Some(data[offset + 1] as i8);
                }
            } else {
                // Legacy format: channel ID directly follows data
                // [9-10]: device number, [11]: device type, [12]: transmission type
                let device_number = u16::from_le_bytes([data[9], data[10]]);
                let device_type_raw = data[11];
                let transmission_type = data[12];

                log::trace!(
                    "Legacy format: dev={device_number}, type={device_type_raw}, trans={transmission_type}"
                );

                device_id = Some((
                    DeviceId {
                        device_number,
                        device_type: device_type_raw,
                        transmission_type,
                    },
                    DeviceType::from_u8(device_type_raw),
                ));

                // Legacy format may have RSSI at position 13 (single byte, signed)
                if data.len() >= 14 {
                    rssi = Some(data[13] as i8);
                }
            }
        }

        // If we didn't get device ID from extended message, we can't identify the device
        let (id, device_type) = device_id?;

        // Process the data payload for common pages
        let page_number = payload[0];

        // Check if this is a new device or an update
        if let Some(existing) = self.discovered.get_mut(&id) {
            existing.last_seen = Instant::now();
            if let Some(r) = rssi {
                existing.rssi = Some(r);
            }

            // Parse common pages
            parse_common_page(existing, page_number, payload);

            Some(DiscoveryEvent::DeviceUpdated(existing.clone()))
        } else {
            let mut device = DiscoveredDevice::new(id, device_type, channel);
            device.rssi = rssi;

            // Queue requests for product info if enabled
            if self.config.request_product_info {
                self.pending_requests
                    .push((channel, common_page::MANUFACTURER_ID));
                self.pending_requests
                    .push((channel, common_page::PRODUCT_INFO));
            }

            self.discovered.insert(id, device.clone());
            log::info!("Discovered {} device: {}", device_type.name(), id);
            let _ = self
                .event_tx
                .try_send(DiscoveryEvent::DeviceFound(device.clone()));
            Some(DiscoveryEvent::DeviceFound(device))
        }
    }

    /// Handle channel response/events
    fn handle_channel_response(&mut self, data: &[u8]) -> Option<DiscoveryEvent> {
        if data.len() < 3 {
            return None;
        }

        let channel = data[0];
        let event_code = data[2];

        if event_code == ResponseCode::RxSearchTimeout as u8 {
            let device_type = self
                .channel_device_types
                .get(&channel)
                .copied()
                .unwrap_or(DeviceType::Unknown(0));

            log::debug!("Search timeout on channel {channel}");
            return Some(DiscoveryEvent::SearchTimeout {
                channel,
                device_type,
            });
        }

        None
    }

    /// Stop scanning and close all channels
    ///
    /// # Errors
    /// Returns an error if disabling extended messages fails.
    pub async fn stop(&mut self) -> Result<()> {
        if !self.running {
            return Ok(());
        }

        self.running = false;
        self.pending_requests.clear();

        // Close all open channels
        for &channel in &self.open_channels.clone() {
            if let Err(e) = self.close_channel(channel).await {
                log::warn!("Failed to close channel {channel}: {e}");
            }
        }
        self.open_channels.clear();
        self.channel_device_types.clear();

        // Disable extended messages
        self.device
            .send(AntMessage::enable_extended_messages(false))
            .await?;
        // Don't wait for response, might fail if device is in odd state

        let _ = self.event_tx.try_send(DiscoveryEvent::Stopped);
        log::info!("Discovery stopped");
        Ok(())
    }

    /// Close a single channel
    async fn close_channel(&mut self, channel: u8) -> Result<()> {
        self.device.send(AntMessage::close_channel(channel)).await?;

        // Wait for channel closed event
        let timeout = Duration::from_secs(2);
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            match self.device.recv_timeout(Duration::from_millis(100)).await {
                Ok(msg) if msg.msg_id == MessageId::ChannelResponse => {
                    if msg.data.len() >= 3
                        && msg.data[0] == channel
                        && msg.data[2] == ResponseCode::ChannelClosed as u8
                    {
                        break;
                    }
                }
                Ok(_) | Err(AntError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }

        // Unassign channel
        self.device
            .send(AntMessage::unassign_channel(channel))
            .await?;
        self.wait_response().await?;

        Ok(())
    }

    /// Get all discovered devices
    pub fn devices(&self) -> impl Iterator<Item = &DiscoveredDevice> {
        self.discovered.values()
    }

    /// Check if discovery is running
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Return the ANT device, consuming the Discovery
    #[must_use]
    pub fn into_device(self) -> AntDevice {
        self.device
    }

    /// Return the network key this discovery was configured with.
    ///
    /// This exists so that [`crate::Session::from_discovery`] can reuse the
    /// key when it consumes the Discovery via [`Discovery::into_device`],
    /// without requiring the caller to supply the key twice.
    #[must_use]
    pub fn network_key(&self) -> [u8; 8] {
        self.config.network_key
    }
}

/// Parse ANT+ common data pages
fn parse_common_page(device: &mut DiscoveredDevice, page: u8, data: &[u8]) {
    match page {
        common_page::MANUFACTURER_ID => {
            // Page 80: Manufacturer's Identification
            // [0]: page (80)
            // [1-2]: reserved
            // [3]: HW revision
            // [4-5]: manufacturer ID (little endian)
            // [6-7]: model number (little endian)
            if data.len() >= 8 {
                device.product_info.hardware_revision = Some(data[3]);
                device.product_info.manufacturer =
                    Some(Manufacturer(u16::from_le_bytes([data[4], data[5]])));
                device.product_info.model_number = Some(u16::from_le_bytes([data[6], data[7]]));
                log::debug!(
                    "Device {} manufacturer: {:?}",
                    device.id,
                    device.product_info.manufacturer.map(|m| m.name())
                );
            }
        }
        common_page::PRODUCT_INFO => {
            // Page 81: Product Information
            // [0]: page (81)
            // [1]: reserved
            // [2]: SW revision (supplemental)
            // [3]: SW revision (main)
            // [4-7]: serial number (little endian, 32-bit)
            if data.len() >= 8 {
                let sw_supp = u16::from(data[2]);
                let sw_main = u16::from(data[3]);
                // Combine: main.supplemental (e.g., 3.2 = 32)
                device.product_info.software_revision = if sw_supp == 0xFF {
                    Some(sw_main)
                } else {
                    Some(sw_main * 10 + sw_supp)
                };
                device.product_info.serial_number =
                    Some(u32::from_le_bytes([data[4], data[5], data[6], data[7]]));
                log::debug!(
                    "Device {} serial: {:?}, SW: {:?}",
                    device.id,
                    device.product_info.serial_number,
                    device.product_info.software_revision
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── DeviceType tests ───────────────────────────────────────────

    #[test]
    fn device_type_from_u8_known_types() {
        assert_eq!(DeviceType::from_u8(120), DeviceType::HeartRate);
        assert_eq!(DeviceType::from_u8(11), DeviceType::BikePower);
        assert_eq!(DeviceType::from_u8(121), DeviceType::BikeSpeedCadence);
        assert_eq!(DeviceType::from_u8(122), DeviceType::BikeCadence);
        assert_eq!(DeviceType::from_u8(123), DeviceType::BikeSpeed);
        assert_eq!(DeviceType::from_u8(17), DeviceType::FitnessEquipment);
    }

    #[test]
    fn device_type_from_u8_unknown() {
        assert_eq!(DeviceType::from_u8(0), DeviceType::Unknown(0));
        assert_eq!(DeviceType::from_u8(99), DeviceType::Unknown(99));
        assert_eq!(DeviceType::from_u8(255), DeviceType::Unknown(255));
    }

    #[test]
    fn device_type_as_u8_roundtrip() {
        for &dt in &[
            DeviceType::HeartRate,
            DeviceType::BikePower,
            DeviceType::BikeSpeedCadence,
            DeviceType::BikeCadence,
            DeviceType::BikeSpeed,
            DeviceType::FitnessEquipment,
            DeviceType::Unknown(42),
        ] {
            assert_eq!(DeviceType::from_u8(dt.as_u8()), dt);
        }
    }

    #[test]
    fn device_type_names() {
        assert_eq!(DeviceType::HeartRate.name(), "Heart Rate");
        assert_eq!(DeviceType::BikePower.name(), "Power Meter");
        assert_eq!(DeviceType::BikeSpeedCadence.name(), "Speed/Cadence");
        assert_eq!(DeviceType::BikeCadence.name(), "Cadence");
        assert_eq!(DeviceType::BikeSpeed.name(), "Speed");
        assert_eq!(DeviceType::FitnessEquipment.name(), "Fitness Equipment");
        assert_eq!(DeviceType::Unknown(99).name(), "Unknown");
    }

    #[test]
    fn device_type_periods() {
        assert_eq!(DeviceType::HeartRate.period(), 8070);
        assert_eq!(DeviceType::BikePower.period(), 8182);
        assert_eq!(DeviceType::BikeSpeedCadence.period(), 8086);
        assert_eq!(DeviceType::BikeCadence.period(), 8102);
        assert_eq!(DeviceType::BikeSpeed.period(), 8118);
        assert_eq!(DeviceType::FitnessEquipment.period(), 8192);
        assert_eq!(DeviceType::Unknown(42).period(), 8192);
    }

    #[test]
    fn device_type_standard_types() {
        let standard = DeviceType::standard_types();
        assert_eq!(standard.len(), 4);
        assert!(standard.contains(&DeviceType::HeartRate));
        assert!(standard.contains(&DeviceType::BikePower));
        assert!(standard.contains(&DeviceType::BikeSpeedCadence));
        assert!(standard.contains(&DeviceType::FitnessEquipment));
    }

    // ── DeviceId tests ─────────────────────────────────────────────

    #[test]
    fn device_id_display() {
        let id = DeviceId {
            device_number: 12345,
            device_type: 120,
            transmission_type: 5,
        };
        assert_eq!(format!("{id}"), "12345:5");
    }

    #[test]
    fn device_id_equality_and_hash() {
        let id1 = DeviceId {
            device_number: 100,
            device_type: 120,
            transmission_type: 1,
        };
        let id2 = DeviceId {
            device_number: 100,
            device_type: 120,
            transmission_type: 1,
        };
        let id3 = DeviceId {
            device_number: 100,
            device_type: 11,
            transmission_type: 1,
        };
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);

        // Verify it works as a HashMap key
        let mut map = HashMap::new();
        map.insert(id1, "hr");
        assert_eq!(map.get(&id2), Some(&"hr"));
        assert_eq!(map.get(&id3), None);
    }

    // ── Manufacturer tests ─────────────────────────────────────────

    #[test]
    fn manufacturer_known_names() {
        assert_eq!(Manufacturer(1).name(), "Garmin");
        assert_eq!(Manufacturer(32).name(), "Wahoo Fitness");
        assert_eq!(Manufacturer(41).name(), "Shimano");
        assert_eq!(Manufacturer(63).name(), "Specialized");
        assert_eq!(Manufacturer(69).name(), "Stages Cycling");
        assert_eq!(Manufacturer(84).name(), "Elite");
        assert_eq!(Manufacturer(87).name(), "Tacx");
        assert_eq!(Manufacturer(131).name(), "Zwift");
        assert_eq!(Manufacturer(134).name(), "Favero");
        assert_eq!(Manufacturer(255).name(), "Development");
    }

    #[test]
    fn manufacturer_unknown() {
        assert_eq!(Manufacturer(999).name(), "Unknown");
        assert_eq!(Manufacturer(0).name(), "Unknown");
    }

    // ── ProductInfo tests ──────────────────────────────────────────

    #[test]
    fn product_info_display_name_unknown_manufacturer() {
        let info = ProductInfo::default();
        assert_eq!(info.display_name(), "Unknown");
    }

    #[test]
    fn product_info_display_name_with_manufacturer() {
        let info = ProductInfo {
            manufacturer: Some(Manufacturer(32)),
            ..Default::default()
        };
        assert_eq!(info.display_name(), "Wahoo Fitness");
    }

    #[test]
    fn product_info_display_name_with_model() {
        let info = ProductInfo {
            manufacturer: Some(Manufacturer(32)),
            model_number: Some(42),
            ..Default::default()
        };
        assert_eq!(info.display_name(), "Wahoo Fitness #42");
    }

    #[test]
    fn product_info_display_name_model_zero_ignored() {
        let info = ProductInfo {
            manufacturer: Some(Manufacturer(1)),
            model_number: Some(0),
            ..Default::default()
        };
        // Model 0 is treated as "no model", should fall back to manufacturer only
        assert_eq!(info.display_name(), "Garmin");
    }

    // ── DiscoveredDevice tests ─────────────────────────────────────

    fn make_device_id(dev_num: u16, dev_type: u8) -> DeviceId {
        DeviceId {
            device_number: dev_num,
            device_type: dev_type,
            transmission_type: 1,
        }
    }

    #[test]
    fn discovered_device_display_name_no_product_info() {
        let id = make_device_id(12345, 120);
        let device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);
        // No product info -> "TypeName [device_number:transmission_type]"
        assert_eq!(device.display_name(), "Heart Rate [12345:1]");
    }

    #[test]
    fn discovered_device_display_name_with_product_info() {
        let id = make_device_id(12345, 120);
        let mut device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);
        device.product_info.manufacturer = Some(Manufacturer(32));
        // With manufacturer -> "Wahoo Fitness (Heart Rate)"
        assert_eq!(device.display_name(), "Wahoo Fitness (Heart Rate)");
    }

    // ── DiscoveryConfig tests ──────────────────────────────────────

    #[test]
    fn discovery_config_new_populates_defaults() {
        let key = [0xAB; 8];
        let config = DiscoveryConfig::new(key);
        assert_eq!(config.network_key, key);
        assert_eq!(config.device_types.len(), 4);
        assert_eq!(config.search_timeout, 0);
        assert!(config.request_product_info);
    }

    // ── parse_common_page tests ────────────────────────────────────

    #[test]
    fn parse_common_page_80_manufacturer_id() {
        let id = make_device_id(100, 120);
        let mut device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);

        // Page 80 data: [page, rsvd, rsvd, hw_rev, mfr_lo, mfr_hi, model_lo, model_hi]
        let data = [
            0x50, // Page 80
            0xFF, // Reserved
            0xFF, // Reserved
            0x05, // HW revision: 5
            0x20, 0x00, // Manufacturer: 32 (Wahoo)
            0x2A, 0x00, // Model: 42
        ];

        parse_common_page(&mut device, common_page::MANUFACTURER_ID, &data);

        assert_eq!(device.product_info.hardware_revision, Some(5));
        assert_eq!(device.product_info.manufacturer, Some(Manufacturer(32)));
        assert_eq!(device.product_info.model_number, Some(42));
    }

    #[test]
    fn parse_common_page_81_product_info() {
        let id = make_device_id(100, 120);
        let mut device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);

        // Page 81 data: [page, rsvd, sw_supp, sw_main, serial(4 bytes)]
        let data = [
            0x51, // Page 81
            0xFF, // Reserved
            0x02, // SW supplemental: 2
            0x03, // SW main: 3 -> combined: 3*10 + 2 = 32
            0x39, 0x30, 0x00, 0x00, // Serial: 12345
        ];

        parse_common_page(&mut device, common_page::PRODUCT_INFO, &data);

        assert_eq!(device.product_info.software_revision, Some(32));
        assert_eq!(device.product_info.serial_number, Some(12345));
    }

    #[test]
    fn parse_common_page_81_supplemental_0xff() {
        let id = make_device_id(100, 120);
        let mut device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);

        // When supplemental is 0xFF, only main revision is used
        let data = [
            0x51, // Page 81
            0xFF, // Reserved
            0xFF, // SW supplemental: invalid
            0x05, // SW main: 5
            0x01, 0x00, 0x00, 0x00, // Serial: 1
        ];

        parse_common_page(&mut device, common_page::PRODUCT_INFO, &data);

        assert_eq!(device.product_info.software_revision, Some(5));
        assert_eq!(device.product_info.serial_number, Some(1));
    }

    #[test]
    fn parse_common_page_short_data_ignored() {
        let id = make_device_id(100, 120);
        let mut device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);

        // Only 4 bytes - too short for either page
        let data = [0x50, 0xFF, 0xFF, 0x05];
        parse_common_page(&mut device, common_page::MANUFACTURER_ID, &data);
        assert_eq!(device.product_info.manufacturer, None);
    }

    #[test]
    fn parse_common_page_unknown_page_ignored() {
        let id = make_device_id(100, 120);
        let mut device = DiscoveredDevice::new(id, DeviceType::HeartRate, 0);

        let data = [0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        // Page 0x10 is not a common page - should be a no-op
        parse_common_page(&mut device, 0x10, &data);
        assert_eq!(device.product_info.manufacturer, None);
        assert_eq!(device.product_info.serial_number, None);
    }

    // ── common_page constants ──────────────────────────────────────

    #[test]
    fn common_page_constants() {
        assert_eq!(common_page::REQUEST_DATA_PAGE, 0x46);
        assert_eq!(common_page::MANUFACTURER_ID, 0x50);
        assert_eq!(common_page::PRODUCT_INFO, 0x51);
    }
}
