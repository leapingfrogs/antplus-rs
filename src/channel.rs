use std::time::Duration;

use crate::error::{AntError, ResponseCode, Result};
use crate::message::{AntMessage, MessageId};
use crate::usb::AntDevice;

/// Default RF frequency for ANT+ (2457 MHz = 2400 + 57).
///
/// This is the radio frequency published in ANT+ documentation and is not
/// covered by the ANT+ Alliance licensing terms.
///
/// The ANT+ *network key*, by contrast, is **not** shipped by this crate. It
/// is distributed by the ANT+ Alliance (thisisant.com) to registered Adopters
/// under a licence that forbids public redistribution. Callers must obtain
/// their own copy and supply it via [`crate::DiscoveryConfig::new`].
pub const ANT_PLUS_RF_FREQUENCY: u8 = 57;

/// Channel type for ANT communication
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ChannelType {
    /// Receive mode (slave)
    Slave = 0x00,
    /// Transmit mode (master)
    Master = 0x10,
    /// Shared receive mode
    SharedSlave = 0x20,
    /// Shared transmit mode
    SharedMaster = 0x30,
}

/// Configuration for an ANT channel
#[derive(Debug, Clone)]
pub struct ChannelConfig {
    /// Channel number (0-7 typically)
    pub channel_number: u8,
    /// Channel type (master/slave)
    pub channel_type: ChannelType,
    /// Network number to use
    pub network_number: u8,
    /// Device number (0 for wildcard search)
    pub device_number: u16,
    /// Device type ID (e.g., 120 for heart rate)
    pub device_type: u8,
    /// Transmission type (0 for wildcard)
    pub transmission_type: u8,
    /// Channel period (32768 / Hz)
    pub period: u16,
    /// RF frequency (MHz - 2400)
    pub rf_frequency: u8,
    /// Search timeout in 2.5 second units (0 = disable, 255 = infinite)
    pub search_timeout: u8,
}

impl ChannelConfig {
    /// Create a new channel config for ANT+ slave mode
    #[must_use]
    pub fn ant_plus_slave(channel_number: u8, device_type: u8, period: u16) -> Self {
        Self {
            channel_number,
            channel_type: ChannelType::Slave,
            network_number: 0,
            device_number: 0, // Wildcard
            device_type,
            transmission_type: 0, // Wildcard
            period,
            rf_frequency: ANT_PLUS_RF_FREQUENCY,
            search_timeout: 30, // 75 seconds
        }
    }

    /// Create config for heart rate monitor (device type 120, 4.06 Hz)
    #[must_use]
    pub fn heart_rate(channel_number: u8) -> Self {
        Self::ant_plus_slave(channel_number, 120, 8070) // 32768/4.06
    }

    /// Create config for bike power meter (device type 11, 4.00 Hz)
    #[must_use]
    pub fn bike_power(channel_number: u8) -> Self {
        Self::ant_plus_slave(channel_number, 11, 8182) // 32768/4
    }

    /// Create config for bike speed/cadence (device type 121/122, 4.00 Hz)
    #[must_use]
    pub fn bike_speed_cadence(channel_number: u8) -> Self {
        Self::ant_plus_slave(channel_number, 121, 8086)
    }

    /// Create config for fitness equipment (device type 17, 4.00 Hz)
    #[must_use]
    pub fn fitness_equipment(channel_number: u8) -> Self {
        Self::ant_plus_slave(channel_number, 17, 8192)
    }
}

/// Manages an ANT channel lifecycle
pub struct Channel<'a> {
    device: &'a mut AntDevice,
    config: ChannelConfig,
    is_open: bool,
}

impl<'a> Channel<'a> {
    /// Create a new channel manager
    pub fn new(device: &'a mut AntDevice, config: ChannelConfig) -> Self {
        Self {
            device,
            config,
            is_open: false,
        }
    }

    /// Set up the network key
    ///
    /// # Errors
    /// Returns an error if the device fails to respond or rejects the key.
    pub async fn set_network_key(&mut self, key: [u8; 8]) -> Result<()> {
        let msg = AntMessage::set_network_key(self.config.network_number, key);
        self.send_and_wait_response(msg).await
    }

    /// Configure and open the channel
    ///
    /// # Errors
    /// Returns an error if any channel configuration step or the open command fails.
    pub async fn open(&mut self) -> Result<()> {
        // Assign channel
        let msg = AntMessage::assign_channel(
            self.config.channel_number,
            self.config.channel_type as u8,
            self.config.network_number,
        );
        self.send_and_wait_response(msg).await?;

        // Set channel ID
        let msg = AntMessage::set_channel_id(
            self.config.channel_number,
            self.config.device_number,
            self.config.device_type,
            self.config.transmission_type,
        );
        self.send_and_wait_response(msg).await?;

        // Set channel period
        let msg = AntMessage::set_channel_period(self.config.channel_number, self.config.period);
        self.send_and_wait_response(msg).await?;

        // Set RF frequency
        let msg =
            AntMessage::set_rf_frequency(self.config.channel_number, self.config.rf_frequency);
        self.send_and_wait_response(msg).await?;

        // Set search timeout
        let msg =
            AntMessage::set_search_timeout(self.config.channel_number, self.config.search_timeout);
        self.send_and_wait_response(msg).await?;

        // Open channel
        let msg = AntMessage::open_channel(self.config.channel_number);
        self.send_and_wait_response(msg).await?;

        self.is_open = true;
        log::info!(
            "Channel {} opened for device type {}",
            self.config.channel_number,
            self.config.device_type
        );

        Ok(())
    }

    /// Close the channel
    ///
    /// # Errors
    /// Returns an error if sending the close command or waiting for confirmation fails.
    pub async fn close(&mut self) -> Result<()> {
        if !self.is_open {
            return Ok(());
        }

        let msg = AntMessage::close_channel(self.config.channel_number);
        self.send_and_wait_response(msg).await?;

        // Wait for channel closed event
        let timeout = Duration::from_secs(2);
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            match self.device.recv_timeout(Duration::from_millis(100)).await {
                Ok(msg) if msg.msg_id == MessageId::ChannelResponse => {
                    if msg.data.len() >= 3 && msg.data[2] == ResponseCode::ChannelClosed as u8 {
                        break;
                    }
                }
                Ok(_) | Err(AntError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }

        self.is_open = false;
        log::info!("Channel {} closed", self.config.channel_number);

        Ok(())
    }

    /// Unassign the channel (release resources)
    ///
    /// # Errors
    /// Returns an error if the unassign command fails.
    pub async fn unassign(&mut self) -> Result<()> {
        let msg = AntMessage::unassign_channel(self.config.channel_number);
        self.send_and_wait_response(msg).await
    }

    /// Send a message and wait for response
    async fn send_and_wait_response(&mut self, msg: AntMessage) -> Result<()> {
        self.device.send(msg).await?;

        let timeout = Duration::from_secs(1);
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            match self.device.recv_timeout(Duration::from_millis(100)).await {
                Ok(resp) if resp.msg_id == MessageId::ChannelResponse => {
                    if resp.data.len() >= 3 {
                        let code = resp.data[2];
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

    /// Check if channel is open
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Get the channel configuration
    #[must_use]
    pub fn config(&self) -> &ChannelConfig {
        &self.config
    }
}

impl Drop for Channel<'_> {
    fn drop(&mut self) {
        if self.is_open {
            log::warn!(
                "Channel {} dropped while still open",
                self.config.channel_number
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Constants ──────────────────────────────────────────────────

    #[test]
    fn ant_plus_rf_frequency_value() {
        assert_eq!(ANT_PLUS_RF_FREQUENCY, 57);
    }

    // ── ChannelType ────────────────────────────────────────────────

    #[test]
    fn channel_type_repr_values() {
        assert_eq!(ChannelType::Slave as u8, 0x00);
        assert_eq!(ChannelType::Master as u8, 0x10);
        assert_eq!(ChannelType::SharedSlave as u8, 0x20);
        assert_eq!(ChannelType::SharedMaster as u8, 0x30);
    }

    // ── ChannelConfig factory methods ──────────────────────────────

    #[test]
    fn ant_plus_slave_defaults() {
        let config = ChannelConfig::ant_plus_slave(2, 120, 8070);
        assert_eq!(config.channel_number, 2);
        assert_eq!(config.channel_type, ChannelType::Slave);
        assert_eq!(config.network_number, 0);
        assert_eq!(config.device_number, 0); // Wildcard
        assert_eq!(config.device_type, 120);
        assert_eq!(config.transmission_type, 0); // Wildcard
        assert_eq!(config.period, 8070);
        assert_eq!(config.rf_frequency, ANT_PLUS_RF_FREQUENCY);
        assert_eq!(config.search_timeout, 30);
    }

    #[test]
    fn heart_rate_config() {
        let config = ChannelConfig::heart_rate(0);
        assert_eq!(config.channel_number, 0);
        assert_eq!(config.device_type, 120);
        assert_eq!(config.period, 8070);
        assert_eq!(config.channel_type, ChannelType::Slave);
    }

    #[test]
    fn bike_power_config() {
        let config = ChannelConfig::bike_power(1);
        assert_eq!(config.channel_number, 1);
        assert_eq!(config.device_type, 11);
        assert_eq!(config.period, 8182);
    }

    #[test]
    fn bike_speed_cadence_config() {
        let config = ChannelConfig::bike_speed_cadence(2);
        assert_eq!(config.channel_number, 2);
        assert_eq!(config.device_type, 121);
        assert_eq!(config.period, 8086);
    }

    #[test]
    fn fitness_equipment_config() {
        let config = ChannelConfig::fitness_equipment(3);
        assert_eq!(config.channel_number, 3);
        assert_eq!(config.device_type, 17);
        assert_eq!(config.period, 8192);
    }
}
