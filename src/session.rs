//! Paired connection management for ANT+ devices.
//!
//! This module provides the Session struct for managing paired connections
//! to ANT+ devices and receiving live data from them.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use crate::channel::{ANT_PLUS_RF_FREQUENCY, ChannelType};
use crate::control::{self, FECapabilities, TrainingMode};
use crate::data::{DeviceData, parse_device_data};
use crate::discovery::{DeviceId, DeviceType, DiscoveredDevice, Discovery, ProductInfo};
use crate::error::{AntError, ResponseCode, Result};
use crate::message::{AntMessage, MessageId};
use crate::usb::AntDevice;
use crate::control::UserConfiguration;

/// Information about a paired ANT+ device
#[derive(Debug, Clone)]
pub struct PairedDevice {
    pub id: DeviceId,
    pub device_type: DeviceType,
    pub channel: u8,
    pub product_info: ProductInfo,
    pub last_data: Option<DeviceData>,
    pub last_update: Instant,
}

/// Events emitted during a paired session
#[derive(Debug, Clone)]
pub enum SessionEvent {
    /// New data received from a paired device
    DataReceived {
        device_id: DeviceId,
        data: DeviceData,
    },
    /// A paired device was disconnected (search timeout)
    DeviceDisconnected { device_id: DeviceId },
}

/// A control command waiting to be sent
struct PendingCommand {
    device_id: DeviceId,
    pages: Vec<[u8; 8]>,
    current_page: usize,
    retries_left: u8,
}

/// State of an in-flight acknowledged command
struct InFlightCommand {
    channel: u8,
    sent_at: Instant,
}

/// Manages paired connections to ANT+ devices
pub struct Session {
    device: AntDevice,
    paired: HashMap<DeviceId, PairedDevice>,
    /// Maps channel number to device ID
    channel_to_device: HashMap<u8, DeviceId>,
    event_tx: mpsc::Sender<SessionEvent>,
    event_rx: mpsc::Receiver<SessionEvent>,
    running: bool,

    /// Command queue for non-blocking control
    command_queue: VecDeque<PendingCommand>,
    /// Currently in-flight acknowledged command
    in_flight: Option<InFlightCommand>,
}

impl Session {
    /// Create a session from a discovery, pairing the selected devices.
    ///
    /// This takes ownership of the Discovery and reconfigures the channels
    /// to receive data from specific devices rather than searching with wildcards.
    ///
    /// # Errors
    /// Returns an error if stopping discovery or configuring any channel fails.
    pub async fn from_discovery(
        mut discovery: Discovery,
        selected: Vec<DiscoveredDevice>,
    ) -> Result<Self> {
        // Stop discovery and take the network key + device. We read the key
        // before `into_device()` because that call consumes the Discovery.
        discovery.stop().await?;
        let network_key = discovery.network_key();
        let mut device = discovery.into_device();

        let (event_tx, event_rx) = mpsc::channel(64);
        let mut paired = HashMap::new();
        let mut channel_to_device = HashMap::new();

        // Enable extended messages for device ID in broadcasts
        device
            .send(AntMessage::enable_extended_messages(true))
            .await?;
        Self::wait_response_static(&mut device).await?;

        // Set up network key on network 0 (inherited from discovery config)
        device
            .send(AntMessage::set_network_key(0, network_key))
            .await?;
        Self::wait_response_static(&mut device).await?;

        // Open a channel for each selected device
        for (idx, discovered) in selected.into_iter().enumerate() {
            let channel = idx as u8;

            // Assign channel as slave (receive mode)
            device
                .send(AntMessage::assign_channel(
                    channel,
                    ChannelType::Slave as u8,
                    0,
                ))
                .await?;
            Self::wait_response_static(&mut device).await?;

            // Set channel ID with specific device parameters
            device
                .send(AntMessage::set_channel_id(
                    channel,
                    discovered.id.device_number,
                    discovered.id.device_type,
                    discovered.id.transmission_type,
                ))
                .await?;
            Self::wait_response_static(&mut device).await?;

            // Set channel period based on device type
            device
                .send(AntMessage::set_channel_period(
                    channel,
                    discovered.device_type.period(),
                ))
                .await?;
            Self::wait_response_static(&mut device).await?;

            // Set RF frequency
            device
                .send(AntMessage::set_rf_frequency(channel, ANT_PLUS_RF_FREQUENCY))
                .await?;
            Self::wait_response_static(&mut device).await?;

            // Set search timeout (30 * 2.5s = 75s before disconnect event)
            device
                .send(AntMessage::set_search_timeout(channel, 30))
                .await?;
            Self::wait_response_static(&mut device).await?;

            // Open channel
            device.send(AntMessage::open_channel(channel)).await?;
            Self::wait_response_static(&mut device).await?;

            log::info!(
                "Paired with {} on channel {}",
                discovered.display_name(),
                channel
            );

            let paired_device = PairedDevice {
                id: discovered.id,
                device_type: discovered.device_type,
                channel,
                product_info: discovered.product_info,
                last_data: None,
                last_update: Instant::now(),
            };

            channel_to_device.insert(channel, discovered.id);
            paired.insert(discovered.id, paired_device);
        }

        Ok(Self {
            device,
            paired,
            channel_to_device,
            event_tx,
            event_rx,
            running: true,
            command_queue: VecDeque::new(),
            in_flight: None,
        })
    }

    /// Wait for a channel response (static version for use during construction)
    async fn wait_response_static(device: &mut AntDevice) -> Result<()> {
        let timeout = Duration::from_secs(1);
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            match device.recv_timeout(Duration::from_millis(100)).await {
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

    /// Wait for a channel response
    async fn wait_response(&mut self) -> Result<()> {
        Self::wait_response_static(&mut self.device).await
    }

    /// Poll for session events. Call this in a loop.
    pub async fn poll(&mut self) -> Option<SessionEvent> {
        // Check for pending events first
        if let Ok(event) = self.event_rx.try_recv() {
            return Some(event);
        }

        if !self.running {
            return None;
        }

        // Process command queue (sends one command per poll if ready)
        self.process_command_queue().await;

        // Non-blocking check for device messages — called every frame,
        // so any data will be picked up within one frame (~16ms).
        match self.device.recv_timeout(Duration::from_millis(0)).await {
            Ok(msg) => self.handle_message(&msg),
            Err(AntError::Timeout) => None,
            Err(e) => {
                log::error!("Session error: {e}");
                None
            }
        }
    }

    /// Process the command queue state machine.
    ///
    /// Checks for in-flight command timeouts and sends the next queued command if idle.
    async fn process_command_queue(&mut self) {
        // Check if in-flight command timed out
        if let Some(ref in_flight) = self.in_flight {
            if in_flight.sent_at.elapsed() > Duration::from_millis(200) {
                log::debug!("Command timeout, will retry");
                // Treat timeout as a failed transmission - retry will happen on next poll
                if let Some(cmd) = self.command_queue.front_mut() {
                    if cmd.retries_left > 0 {
                        cmd.retries_left -= 1;
                    } else {
                        log::warn!("Control command timed out after retries, skipping page");
                        cmd.current_page += 1;
                        cmd.retries_left = 3;
                        if cmd.current_page >= cmd.pages.len() {
                            self.command_queue.pop_front();
                        }
                    }
                }
                self.in_flight = None;
            }
            // Don't send new command while one is in flight
            return;
        }

        // Send next command from queue
        if let Some(cmd) = self.command_queue.front() {
            if cmd.current_page < cmd.pages.len() {
                if let Ok(channel) = self.get_channel(cmd.device_id) {
                    let page = cmd.pages[cmd.current_page];
                    let mut msg_data = Vec::with_capacity(9);
                    msg_data.push(channel);
                    msg_data.extend_from_slice(&page);

                    if self
                        .device
                        .send(AntMessage::new(MessageId::AcknowledgedData, msg_data))
                        .await
                        .is_ok()
                    {
                        self.in_flight = Some(InFlightCommand {
                            channel,
                            sent_at: Instant::now(),
                        });
                    }
                } else {
                    // Device no longer paired, remove command
                    self.command_queue.pop_front();
                }
            } else {
                // All pages sent, remove command
                self.command_queue.pop_front();
            }
        }
    }

    /// Handle an incoming ANT message
    fn handle_message(&mut self, msg: &AntMessage) -> Option<SessionEvent> {
        match msg.msg_id {
            MessageId::BroadcastData | MessageId::AcknowledgedData => {
                self.handle_broadcast(&msg.data)
            }
            MessageId::ChannelResponse => self.handle_channel_response(&msg.data),
            _ => None,
        }
    }

    /// Handle broadcast data and parse device-specific data
    fn handle_broadcast(&mut self, data: &[u8]) -> Option<SessionEvent> {
        // Minimum: channel (1) + data (8) = 9 bytes
        if data.len() < 9 {
            return None;
        }

        let channel = data[0];
        let payload = &data[1..9];
        let page_number = payload[0];

        // Find the device for this channel
        let device_id = *self.channel_to_device.get(&channel)?;
        let paired_device = self.paired.get_mut(&device_id)?;

        // Log timing for diagnostics (trace level to avoid spam)
        let time_since_last = paired_device.last_update.elapsed();
        log::trace!(
            "ANT+ recv: ch={} page=0x{:02X} dt={:.0}ms",
            channel,
            page_number,
            time_since_last.as_secs_f32() * 1000.0
        );

        // Parse device-specific data
        if let Some(device_data) = parse_device_data(device_id.device_type, payload) {
            paired_device.last_data = Some(device_data.clone());
            paired_device.last_update = Instant::now();

            let event = SessionEvent::DataReceived {
                device_id,
                data: device_data,
            };
            let _ = self.event_tx.try_send(event.clone());
            return Some(event);
        }

        None
    }

    /// Handle channel response/events
    fn handle_channel_response(&mut self, data: &[u8]) -> Option<SessionEvent> {
        if data.len() < 3 {
            return None;
        }

        let channel = data[0];
        let event_code = data[2];

        // Handle ACK/NACK for in-flight command
        if let Some(ref in_flight) = self.in_flight
            && channel == in_flight.channel
        {
            match event_code {
                c if c == ResponseCode::TransferTxCompleted as u8 => {
                    log::debug!("Control command acknowledged");
                    // Move to next page or complete command
                    if let Some(cmd) = self.command_queue.front_mut() {
                        cmd.current_page += 1;
                        cmd.retries_left = 3; // Reset retries for next page
                        if cmd.current_page >= cmd.pages.len() {
                            self.command_queue.pop_front();
                        }
                    }
                    self.in_flight = None;
                }
                c if c == ResponseCode::TransferTxFailed as u8 => {
                    log::debug!("Control command not acknowledged");
                    // Retry logic
                    if let Some(cmd) = self.command_queue.front_mut() {
                        if cmd.retries_left > 0 {
                            cmd.retries_left -= 1;
                            // Will retry on next poll
                        } else {
                            log::warn!("Control command failed after retries, skipping page");
                            cmd.current_page += 1;
                            cmd.retries_left = 3;
                            if cmd.current_page >= cmd.pages.len() {
                                self.command_queue.pop_front();
                            }
                        }
                    }
                    self.in_flight = None;
                }
                // Ignore other response codes (NoError, RxFail, etc.)
                _ => {}
            }
        }

        // Search timeout means device disconnected
        if event_code == ResponseCode::RxSearchTimeout as u8
            && let Some(&device_id) = self.channel_to_device.get(&channel)
        {
            log::warn!("Device {device_id} disconnected (search timeout)");
            // Clear any pending commands for this device
            self.command_queue.retain(|cmd| cmd.device_id != device_id);
            if self.in_flight.as_ref().map(|f| f.channel) == Some(channel) {
                self.in_flight = None;
            }
            let event = SessionEvent::DeviceDisconnected { device_id };
            let _ = self.event_tx.try_send(event.clone());
            return Some(event);
        }

        None
    }

    /// Get current data for a device
    #[must_use]
    pub fn get_data(&self, id: &DeviceId) -> Option<&DeviceData> {
        self.paired.get(id).and_then(|d| d.last_data.as_ref())
    }

    /// Get all paired devices
    pub fn devices(&self) -> impl Iterator<Item = &PairedDevice> {
        self.paired.values()
    }

    /// Get a specific paired device by ID
    #[must_use]
    pub fn get_device(&self, id: &DeviceId) -> Option<&PairedDevice> {
        self.paired.get(id)
    }

    /// Get the channel number for a paired device
    fn get_channel(&self, device_id: DeviceId) -> Result<u8> {
        self.paired
            .get(&device_id)
            .map(|d| d.channel)
            .ok_or(AntError::InvalidMessage("device not paired".into()))
    }

    /// Send a control command to the fitness equipment.
    ///
    /// This sends an acknowledged data message with the given 8-byte payload.
    /// Retries up to 3 times if the transmission fails.
    ///
    /// # Errors
    /// Returns an error if the device is not paired or communication fails.
    pub async fn send_control(&mut self, device_id: &DeviceId, data: [u8; 8]) -> Result<()> {
        let channel = self.get_channel(*device_id)?;

        // Retry up to 3 times
        for attempt in 0..3 {
            if attempt > 0 {
                // Small delay before retry
                tokio::time::sleep(Duration::from_millis(100)).await;
                log::debug!("Retrying control command, attempt {}", attempt + 1);
            }

            let mut msg_data = Vec::with_capacity(9);
            msg_data.push(channel);
            msg_data.extend_from_slice(&data);

            self.device
                .send(AntMessage::new(MessageId::AcknowledgedData, msg_data))
                .await?;

            // Wait for transfer result
            let timeout = Duration::from_millis(500);
            let deadline = tokio::time::Instant::now() + timeout;

            while tokio::time::Instant::now() < deadline {
                match self.device.recv_timeout(Duration::from_millis(50)).await {
                    Ok(msg) if msg.msg_id == MessageId::ChannelResponse => {
                        if msg.data.len() >= 3 && msg.data[0] == channel {
                            let code = msg.data[2];
                            match code {
                                // Transfer completed successfully - device acknowledged
                                c if c == ResponseCode::TransferTxCompleted as u8 => {
                                    log::debug!("Control command acknowledged by device");
                                    return Ok(());
                                }
                                // Transfer failed - device didn't acknowledge, retry
                                c if c == ResponseCode::TransferTxFailed as u8 => {
                                    log::debug!("Control command not acknowledged, will retry");
                                    break; // Break inner loop to retry
                                }
                                // Normal channel events or transfer in progress - keep waiting
                                c if c == ResponseCode::NoError as u8
                                    || c == ResponseCode::RxFail as u8
                                    || c == ResponseCode::TxComplete as u8
                                    || c == ResponseCode::TransferInProgress as u8 => {}
                                // Other errors - return immediately
                                _ => {
                                    return Err(AntError::ChannelError(code));
                                }
                            }
                        }
                    }
                    Ok(_) | Err(AntError::Timeout) => {}
                    Err(e) => return Err(e),
                }
            }
        }

        // All retries exhausted - command may still work, just wasn't acknowledged
        log::warn!("Control command not acknowledged after retries");
        Ok(())
    }

    /// Set the training mode for a fitness equipment device (blocking).
    ///
    /// For simulation mode, this sends both wind resistance and track resistance pages.
    /// Use `queue_training_mode()` for non-blocking operation.
    ///
    /// # Errors
    /// Returns an error if sending control commands to the device fails.
    pub async fn set_training_mode_blocking(
        &mut self,
        device_id: &DeviceId,
        mode: &TrainingMode,
        config: &UserConfiguration,
    ) -> Result<()> {
        match mode {
            TrainingMode::None => {
                // Send 0% resistance to release control
                self.send_control(device_id, control::page::basic_resistance(0.0))
                    .await
            }
            TrainingMode::BasicResistance { resistance_percent } => {
                self.send_control(
                    device_id,
                    control::page::basic_resistance(*resistance_percent),
                )
                .await
            }
            TrainingMode::TargetPower { power_watts } => {
                self.send_control(device_id, control::page::target_power(*power_watts))
                    .await
            }
            TrainingMode::Simulation {
                grade_percent,
                wind_speed_kmh,
            } => {
                // Send user configuration first
                self.send_control(device_id, control::page::user_configuration(config))
                    .await?;

                // Small delay to let device process
                tokio::time::sleep(Duration::from_millis(50)).await;

                // Send wind resistance
                self.send_control(
                    device_id,
                    control::page::wind_resistance(
                        config.wind_resistance_coefficient,
                        *wind_speed_kmh,
                        1.0,
                    ),
                )
                .await?;

                // Small delay to let device process
                tokio::time::sleep(Duration::from_millis(50)).await;

                // Send track resistance (this is the main one that sets the grade)
                self.send_control(
                    device_id,
                    control::page::track_resistance(
                        *grade_percent,
                        config.rolling_resistance_coefficient,
                    ),
                )
                .await
            }
        }
    }

    /// Queue a training mode change (non-blocking).
    ///
    /// Returns immediately; commands are sent during `poll()`.
    /// For simulation mode, this queues all 3 control pages.
    /// Use `queue_grade_update()` for grade-only changes during route navigation.
    ///
    /// # Errors
    /// Returns an error if the device is not paired.
    pub fn queue_training_mode(
        &mut self,
        device_id: &DeviceId,
        mode: &TrainingMode,
        config: &UserConfiguration,
    ) -> Result<()> {
        // Validate device exists
        let _channel = self.get_channel(*device_id)?;

        // Build pages for this mode
        let pages = match mode {
            TrainingMode::None => {
                vec![control::page::basic_resistance(0.0)]
            }
            TrainingMode::BasicResistance { resistance_percent } => {
                vec![control::page::basic_resistance(*resistance_percent)]
            }
            TrainingMode::TargetPower { power_watts } => {
                vec![control::page::target_power(*power_watts)]
            }
            TrainingMode::Simulation {
                grade_percent,
                wind_speed_kmh,
            } => {
                vec![
                    control::page::user_configuration(config),
                    control::page::wind_resistance(
                        config.wind_resistance_coefficient,
                        *wind_speed_kmh,
                        1.0,
                    ),
                    control::page::track_resistance(
                        *grade_percent,
                        config.rolling_resistance_coefficient,
                    ),
                ]
            }
        };

        // Remove any pending commands for same device (only latest matters)
        self.command_queue.retain(|cmd| cmd.device_id != *device_id);

        // Also clear in-flight if it's for this device (ACK will be orphaned)
        if let Some(ref in_flight) = self.in_flight
            && self.get_channel(*device_id).ok() == Some(in_flight.channel)
        {
            self.in_flight = None;
        }

        self.command_queue.push_back(PendingCommand {
            device_id: *device_id,
            pages,
            current_page: 0,
            retries_left: 3,
        });

        Ok(())
    }

    /// Queue a grade-only update for simulation mode (non-blocking).
    ///
    /// This only sends the track resistance page, not `user_config` or wind.
    /// Use this for ongoing grade changes during route navigation.
    /// Use `queue_training_mode()` for initial mode setup.
    ///
    /// # Errors
    /// Returns an error if the device is not paired.
    pub fn queue_grade_update(
        &mut self,
        device_id: &DeviceId,
        grade_percent: f32,
        rolling_resistance: f32,
    ) -> Result<()> {
        // Validate device exists
        let _channel = self.get_channel(*device_id)?;

        // Only send track resistance page for grade updates
        let pages = vec![control::page::track_resistance(
            grade_percent,
            rolling_resistance,
        )];

        // Remove any pending commands for same device
        self.command_queue.retain(|cmd| cmd.device_id != *device_id);

        // Clear in-flight if it's for this device
        if let Some(ref in_flight) = self.in_flight
            && self.get_channel(*device_id).ok() == Some(in_flight.channel)
        {
            self.in_flight = None;
        }

        self.command_queue.push_back(PendingCommand {
            device_id: *device_id,
            pages,
            current_page: 0,
            retries_left: 3,
        });

        Ok(())
    }

    /// Request FE capabilities from a fitness equipment device.
    ///
    /// # Errors
    /// Returns an error if sending the capabilities request fails.
    pub async fn request_capabilities(&mut self, device_id: &DeviceId) -> Result<()> {
        self.send_control(device_id, control::page::request_capabilities())
            .await
    }

    /// Parse received data for FE capabilities (page 54).
    ///
    /// Returns capabilities if the data contains page 54.
    #[must_use]
    pub fn parse_fe_capabilities(data: &[u8]) -> Option<FECapabilities> {
        if data.len() >= 8 {
            control::parse_capabilities(data)
        } else {
            None
        }
    }

    /// Disconnect all devices and return the `AntDevice`
    ///
    /// # Errors
    /// Returns an error if disabling extended messages fails.
    pub async fn disconnect(mut self) -> Result<AntDevice> {
        self.running = false;

        // Reset any FE-C trainers to zero resistance before closing channels
        let fe_devices: Vec<DeviceId> = self
            .paired
            .values()
            .filter(|d| d.device_type == DeviceType::FitnessEquipment)
            .map(|d| d.id)
            .collect();

        for fe_id in &fe_devices {
            if let Err(e) = self
                .send_control(fe_id, control::page::basic_resistance(0.0))
                .await
            {
                log::warn!("Failed to reset trainer {fe_id}: {e}");
            }
        }

        // Collect channels to close first to avoid borrow issues
        let channels: Vec<u8> = self.channel_to_device.keys().copied().collect();

        // Close all channels
        for channel in channels {
            if let Err(e) = self.close_channel(channel).await {
                log::warn!("Failed to close channel {channel}: {e}");
            }
        }

        // Disable extended messages
        self.device
            .send(AntMessage::enable_extended_messages(false))
            .await?;

        Ok(self.device)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── parse_fe_capabilities ──────────────────────────────────────

    #[test]
    fn parse_fe_capabilities_all_modes() {
        // Page 54 with all modes supported, max resistance 1000N
        let data = [
            0x36, // Page 54
            0xFF, // Reserved
            0xFF, // Reserved
            0xFF, // Reserved
            0xFF, // Reserved
            0x07, // Supported modes: basic(1) + target_power(2) + simulation(4) = 7
            0xE8, 0x03, // Max resistance: 1000N (little endian)
        ];
        let caps = Session::parse_fe_capabilities(&data).unwrap();
        assert!(caps.supports_basic_resistance);
        assert!(caps.supports_target_power);
        assert!(caps.supports_simulation);
        assert_eq!(caps.max_resistance_newtons, Some(1000));
    }

    #[test]
    fn parse_fe_capabilities_simulation_only() {
        let data = [
            0x36, // Page 54
            0xFF, 0xFF, 0xFF, 0xFF, // Reserved
            0x04, // Only simulation mode
            0xFF, 0xFF, // Max resistance: invalid
        ];
        let caps = Session::parse_fe_capabilities(&data).unwrap();
        assert!(!caps.supports_basic_resistance);
        assert!(!caps.supports_target_power);
        assert!(caps.supports_simulation);
        assert_eq!(caps.max_resistance_newtons, None);
    }

    #[test]
    fn parse_fe_capabilities_wrong_page() {
        // Not page 54 - should return None
        let data = [
            0x10, // Page 16 (not capabilities)
            0xFF, 0xFF, 0xFF, 0xFF, 0x07, 0xE8, 0x03,
        ];
        assert!(Session::parse_fe_capabilities(&data).is_none());
    }

    #[test]
    fn parse_fe_capabilities_too_short() {
        let data = [0x36, 0xFF, 0xFF];
        assert!(Session::parse_fe_capabilities(&data).is_none());
    }

    #[test]
    fn parse_fe_capabilities_no_modes() {
        let data = [
            0x36, // Page 54
            0xFF, 0xFF, 0xFF, 0xFF, // Reserved
            0x00, // No modes supported
            0xFF, 0xFF, // Max resistance: invalid
        ];
        let caps = Session::parse_fe_capabilities(&data).unwrap();
        assert!(!caps.supports_basic_resistance);
        assert!(!caps.supports_target_power);
        assert!(!caps.supports_simulation);
    }
}
