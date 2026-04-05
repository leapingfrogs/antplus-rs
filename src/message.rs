use crate::error::{AntError, Result};

pub const SYNC_BYTE: u8 = 0xA4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageId {
    // Configuration messages (Host → ANT)
    UnassignChannel = 0x41,
    AssignChannel = 0x42,
    SetChannelPeriod = 0x43,
    SetSearchTimeout = 0x44,
    SetRfFrequency = 0x45,
    SetNetworkKey = 0x46,
    SetTransmitPower = 0x47,
    SetChannelId = 0x51,
    SetLowPrioritySearchTimeout = 0x63,

    // Control messages
    SystemReset = 0x4A,
    OpenChannel = 0x4B,
    CloseChannel = 0x4C,
    RequestMessage = 0x4D,

    // Extended messages
    EnableExtendedMessages = 0x66,

    // Data messages
    BroadcastData = 0x4E,
    AcknowledgedData = 0x4F,
    BurstTransferData = 0x50,

    // Response/Event messages
    ChannelResponse = 0x40,
    StartupMessage = 0x6F,
    Capabilities = 0x54,
    AntVersion = 0x3E,
    SerialNumber = 0x61,
}

impl MessageId {
    #[must_use]
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0x41 => Some(Self::UnassignChannel),
            0x42 => Some(Self::AssignChannel),
            0x43 => Some(Self::SetChannelPeriod),
            0x44 => Some(Self::SetSearchTimeout),
            0x45 => Some(Self::SetRfFrequency),
            0x46 => Some(Self::SetNetworkKey),
            0x47 => Some(Self::SetTransmitPower),
            0x51 => Some(Self::SetChannelId),
            0x63 => Some(Self::SetLowPrioritySearchTimeout),
            0x4A => Some(Self::SystemReset),
            0x4B => Some(Self::OpenChannel),
            0x4C => Some(Self::CloseChannel),
            0x4D => Some(Self::RequestMessage),
            0x66 => Some(Self::EnableExtendedMessages),
            0x4E => Some(Self::BroadcastData),
            0x4F => Some(Self::AcknowledgedData),
            0x50 => Some(Self::BurstTransferData),
            0x40 => Some(Self::ChannelResponse),
            0x6F => Some(Self::StartupMessage),
            0x54 => Some(Self::Capabilities),
            0x3E => Some(Self::AntVersion),
            0x61 => Some(Self::SerialNumber),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AntMessage {
    pub msg_id: MessageId,
    pub data: Vec<u8>,
}

impl AntMessage {
    #[must_use]
    pub fn new(msg_id: MessageId, data: Vec<u8>) -> Self {
        Self { msg_id, data }
    }

    #[must_use]
    pub fn system_reset() -> Self {
        Self::new(MessageId::SystemReset, vec![0x00])
    }

    #[must_use]
    pub fn request_message(channel: u8, msg_id: MessageId) -> Self {
        Self::new(MessageId::RequestMessage, vec![channel, msg_id as u8])
    }

    #[must_use]
    pub fn assign_channel(channel: u8, channel_type: u8, network: u8) -> Self {
        Self::new(
            MessageId::AssignChannel,
            vec![channel, channel_type, network],
        )
    }

    #[must_use]
    pub fn set_channel_id(channel: u8, device_num: u16, device_type: u8, trans_type: u8) -> Self {
        Self::new(
            MessageId::SetChannelId,
            vec![
                channel,
                (device_num & 0xFF) as u8,
                ((device_num >> 8) & 0xFF) as u8,
                device_type,
                trans_type,
            ],
        )
    }

    #[must_use]
    pub fn set_channel_period(channel: u8, period: u16) -> Self {
        Self::new(
            MessageId::SetChannelPeriod,
            vec![channel, (period & 0xFF) as u8, ((period >> 8) & 0xFF) as u8],
        )
    }

    #[must_use]
    pub fn set_rf_frequency(channel: u8, frequency: u8) -> Self {
        Self::new(MessageId::SetRfFrequency, vec![channel, frequency])
    }

    #[must_use]
    pub fn set_network_key(network: u8, key: [u8; 8]) -> Self {
        let mut data = vec![network];
        data.extend_from_slice(&key);
        Self::new(MessageId::SetNetworkKey, data)
    }

    #[must_use]
    pub fn set_search_timeout(channel: u8, timeout: u8) -> Self {
        Self::new(MessageId::SetSearchTimeout, vec![channel, timeout])
    }

    #[must_use]
    pub fn open_channel(channel: u8) -> Self {
        Self::new(MessageId::OpenChannel, vec![channel])
    }

    #[must_use]
    pub fn close_channel(channel: u8) -> Self {
        Self::new(MessageId::CloseChannel, vec![channel])
    }

    #[must_use]
    pub fn unassign_channel(channel: u8) -> Self {
        Self::new(MessageId::UnassignChannel, vec![channel])
    }

    #[must_use]
    pub fn enable_extended_messages(enable: bool) -> Self {
        Self::new(
            MessageId::EnableExtendedMessages,
            vec![0x00, u8::from(enable)],
        )
    }
}

/// Calculate checksum by `XORing` all bytes
#[must_use]
pub fn calculate_checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |acc, &b| acc ^ b)
}

/// Encode an ANT message into wire format
/// Format: [SYNC:1] [LENGTH:1] [`MSG_ID:1`] [DATA:N] [CHECKSUM:1]
#[must_use]
pub fn encode(msg: &AntMessage) -> Vec<u8> {
    let length = msg.data.len() as u8;
    let mut bytes = Vec::with_capacity(4 + msg.data.len());

    bytes.push(SYNC_BYTE);
    bytes.push(length);
    bytes.push(msg.msg_id as u8);
    bytes.extend_from_slice(&msg.data);

    let checksum = calculate_checksum(&bytes);
    bytes.push(checksum);

    bytes
}

/// Decode an ANT message from wire format
/// Returns the message and the number of bytes consumed
///
/// # Errors
/// Returns an error if the message is too short, has an invalid checksum,
/// or contains an unknown message ID.
pub fn decode(bytes: &[u8]) -> Result<(AntMessage, usize)> {
    if bytes.len() < 4 {
        return Err(AntError::InvalidMessage("message too short".into()));
    }

    // Find sync byte
    let sync_pos = bytes
        .iter()
        .position(|&b| b == SYNC_BYTE)
        .ok_or_else(|| AntError::InvalidMessage("no sync byte found".into()))?;

    let bytes = &bytes[sync_pos..];
    if bytes.len() < 4 {
        return Err(AntError::InvalidMessage(
            "message too short after sync".into(),
        ));
    }

    let length = bytes[1] as usize;
    let total_length = 4 + length; // SYNC + LENGTH + MSG_ID + DATA + CHECKSUM

    if bytes.len() < total_length {
        return Err(AntError::InvalidMessage(format!(
            "incomplete message: expected {} bytes, got {}",
            total_length,
            bytes.len()
        )));
    }

    // Verify checksum
    let expected_checksum = calculate_checksum(&bytes[..total_length - 1]);
    let actual_checksum = bytes[total_length - 1];
    if expected_checksum != actual_checksum {
        return Err(AntError::ChecksumError);
    }

    let msg_id = MessageId::from_u8(bytes[2]).ok_or_else(|| {
        AntError::InvalidMessage(format!("unknown message ID: 0x{:02x}", bytes[2]))
    })?;

    let data = bytes[3..3 + length].to_vec();

    Ok((AntMessage { msg_id, data }, sync_pos + total_length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_system_reset() {
        let msg = AntMessage::system_reset();
        let encoded = encode(&msg);
        // SYNC=0xA4, LEN=0x01, ID=0x4A, DATA=0x00, CHECKSUM
        assert_eq!(encoded[0], 0xA4); // SYNC
        assert_eq!(encoded[1], 0x01); // LENGTH
        assert_eq!(encoded[2], 0x4A); // MSG_ID
        assert_eq!(encoded[3], 0x00); // DATA
        // Checksum: 0xA4 ^ 0x01 ^ 0x4A ^ 0x00 = 0xEF
        assert_eq!(encoded[4], 0xEF);
    }

    #[test]
    fn test_decode_valid_message() {
        let bytes = vec![0xA4, 0x01, 0x4A, 0x00, 0xEF];
        let (msg, consumed) = decode(&bytes).unwrap();
        assert_eq!(msg.msg_id, MessageId::SystemReset);
        assert_eq!(msg.data, vec![0x00]);
        assert_eq!(consumed, 5);
    }

    #[test]
    fn test_decode_checksum_error() {
        let bytes = vec![0xA4, 0x01, 0x4A, 0x00, 0xFF]; // Wrong checksum
        assert!(matches!(decode(&bytes), Err(AntError::ChecksumError)));
    }

    #[test]
    fn test_roundtrip() {
        let original = AntMessage::set_channel_id(0, 12345, 120, 0x01);
        let encoded = encode(&original);
        let (decoded, _) = decode(&encoded).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn test_checksum_calculation() {
        // 0xA4 ^ 0x01 ^ 0x4A ^ 0x00 = 0xEF
        assert_eq!(calculate_checksum(&[0xA4, 0x01, 0x4A, 0x00]), 0xEF);
    }

    // --- MessageId::from_u8 ---

    #[test]
    fn test_message_id_from_u8_all_known() {
        assert_eq!(MessageId::from_u8(0x41), Some(MessageId::UnassignChannel));
        assert_eq!(MessageId::from_u8(0x42), Some(MessageId::AssignChannel));
        assert_eq!(MessageId::from_u8(0x43), Some(MessageId::SetChannelPeriod));
        assert_eq!(MessageId::from_u8(0x44), Some(MessageId::SetSearchTimeout));
        assert_eq!(MessageId::from_u8(0x45), Some(MessageId::SetRfFrequency));
        assert_eq!(MessageId::from_u8(0x46), Some(MessageId::SetNetworkKey));
        assert_eq!(MessageId::from_u8(0x47), Some(MessageId::SetTransmitPower));
        assert_eq!(MessageId::from_u8(0x51), Some(MessageId::SetChannelId));
        assert_eq!(
            MessageId::from_u8(0x63),
            Some(MessageId::SetLowPrioritySearchTimeout)
        );
        assert_eq!(MessageId::from_u8(0x4A), Some(MessageId::SystemReset));
        assert_eq!(MessageId::from_u8(0x4B), Some(MessageId::OpenChannel));
        assert_eq!(MessageId::from_u8(0x4C), Some(MessageId::CloseChannel));
        assert_eq!(MessageId::from_u8(0x4D), Some(MessageId::RequestMessage));
        assert_eq!(
            MessageId::from_u8(0x66),
            Some(MessageId::EnableExtendedMessages)
        );
        assert_eq!(MessageId::from_u8(0x4E), Some(MessageId::BroadcastData));
        assert_eq!(MessageId::from_u8(0x4F), Some(MessageId::AcknowledgedData));
        assert_eq!(MessageId::from_u8(0x50), Some(MessageId::BurstTransferData));
        assert_eq!(MessageId::from_u8(0x40), Some(MessageId::ChannelResponse));
        assert_eq!(MessageId::from_u8(0x6F), Some(MessageId::StartupMessage));
        assert_eq!(MessageId::from_u8(0x54), Some(MessageId::Capabilities));
        assert_eq!(MessageId::from_u8(0x3E), Some(MessageId::AntVersion));
        assert_eq!(MessageId::from_u8(0x61), Some(MessageId::SerialNumber));
    }

    #[test]
    fn test_message_id_from_u8_unknown() {
        assert_eq!(MessageId::from_u8(0x00), None);
        assert_eq!(MessageId::from_u8(0xFF), None);
        assert_eq!(MessageId::from_u8(0x01), None);
    }

    // --- decode error paths ---

    #[test]
    fn test_decode_too_short() {
        let result = decode(&[0xA4, 0x01, 0x4A]);
        assert!(matches!(result, Err(AntError::InvalidMessage(_))));
    }

    #[test]
    fn test_decode_no_sync_byte() {
        let result = decode(&[0x00, 0x01, 0x4A, 0x00, 0xEF]);
        assert!(matches!(result, Err(AntError::InvalidMessage(_))));
    }

    #[test]
    fn test_decode_too_short_after_sync() {
        // Sync byte preceded by garbage, then too short
        let result = decode(&[0x00, 0x00, 0xA4, 0x01]);
        assert!(matches!(result, Err(AntError::InvalidMessage(_))));
    }

    #[test]
    fn test_decode_incomplete_message() {
        // Claims 5 bytes of data but only has 1
        let result = decode(&[0xA4, 0x05, 0x4A, 0x00, 0xEF]);
        assert!(matches!(result, Err(AntError::InvalidMessage(_))));
    }

    #[test]
    fn test_decode_unknown_message_id() {
        // Valid checksum but unknown message ID (0x01)
        let bytes = [0xA4, 0x01, 0x01, 0x00];
        let checksum = calculate_checksum(&bytes);
        let mut full = bytes.to_vec();
        full.push(checksum);

        let result = decode(&full);
        assert!(matches!(result, Err(AntError::InvalidMessage(_))));
    }

    #[test]
    fn test_decode_skips_garbage_before_sync() {
        // Garbage bytes before the sync byte
        let mut bytes = vec![0x00, 0x01, 0x02]; // garbage
        bytes.extend_from_slice(&[0xA4, 0x01, 0x4A, 0x00, 0xEF]); // valid message

        let (msg, consumed) = decode(&bytes).unwrap();
        assert_eq!(msg.msg_id, MessageId::SystemReset);
        assert_eq!(consumed, 3 + 5); // 3 garbage + 5 message
    }

    // --- Message constructors ---

    #[test]
    fn test_assign_channel() {
        let msg = AntMessage::assign_channel(0, 0x00, 0);
        assert_eq!(msg.msg_id, MessageId::AssignChannel);
        assert_eq!(msg.data, vec![0, 0x00, 0]);
    }

    #[test]
    fn test_set_channel_id() {
        let msg = AntMessage::set_channel_id(0, 0x1234, 120, 0x05);
        assert_eq!(msg.msg_id, MessageId::SetChannelId);
        assert_eq!(msg.data[0], 0); // channel
        assert_eq!(msg.data[1], 0x34); // device_num low
        assert_eq!(msg.data[2], 0x12); // device_num high
        assert_eq!(msg.data[3], 120); // device_type
        assert_eq!(msg.data[4], 0x05); // trans_type
    }

    #[test]
    fn test_set_channel_period() {
        let msg = AntMessage::set_channel_period(0, 8070);
        assert_eq!(msg.msg_id, MessageId::SetChannelPeriod);
        assert_eq!(msg.data[0], 0); // channel
        assert_eq!(msg.data[1], (8070 & 0xFF) as u8); // low byte
        assert_eq!(msg.data[2], ((8070 >> 8) & 0xFF) as u8); // high byte
    }

    #[test]
    fn test_set_rf_frequency() {
        let msg = AntMessage::set_rf_frequency(0, 57);
        assert_eq!(msg.msg_id, MessageId::SetRfFrequency);
        assert_eq!(msg.data, vec![0, 57]);
    }

    #[test]
    fn test_set_network_key() {
        // Arbitrary 8 bytes — the real ANT+ network key is licensed and must
        // be supplied by the caller via DiscoveryConfig, not baked into tests.
        let key = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let msg = AntMessage::set_network_key(0, key);
        assert_eq!(msg.msg_id, MessageId::SetNetworkKey);
        assert_eq!(msg.data[0], 0); // network
        assert_eq!(&msg.data[1..], &key);
    }

    #[test]
    fn test_set_search_timeout() {
        let msg = AntMessage::set_search_timeout(0, 30);
        assert_eq!(msg.msg_id, MessageId::SetSearchTimeout);
        assert_eq!(msg.data, vec![0, 30]);
    }

    #[test]
    fn test_open_channel() {
        let msg = AntMessage::open_channel(1);
        assert_eq!(msg.msg_id, MessageId::OpenChannel);
        assert_eq!(msg.data, vec![1]);
    }

    #[test]
    fn test_close_channel() {
        let msg = AntMessage::close_channel(2);
        assert_eq!(msg.msg_id, MessageId::CloseChannel);
        assert_eq!(msg.data, vec![2]);
    }

    #[test]
    fn test_unassign_channel() {
        let msg = AntMessage::unassign_channel(3);
        assert_eq!(msg.msg_id, MessageId::UnassignChannel);
        assert_eq!(msg.data, vec![3]);
    }

    #[test]
    fn test_enable_extended_messages_on() {
        let msg = AntMessage::enable_extended_messages(true);
        assert_eq!(msg.msg_id, MessageId::EnableExtendedMessages);
        assert_eq!(msg.data, vec![0x00, 0x01]);
    }

    #[test]
    fn test_enable_extended_messages_off() {
        let msg = AntMessage::enable_extended_messages(false);
        assert_eq!(msg.msg_id, MessageId::EnableExtendedMessages);
        assert_eq!(msg.data, vec![0x00, 0x00]);
    }

    #[test]
    fn test_request_message() {
        let msg = AntMessage::request_message(0, MessageId::Capabilities);
        assert_eq!(msg.msg_id, MessageId::RequestMessage);
        assert_eq!(msg.data, vec![0, 0x54]);
    }

    // --- Roundtrip for all constructors ---

    #[test]
    fn test_roundtrip_assign_channel() {
        let original = AntMessage::assign_channel(1, 0x00, 0);
        let encoded = encode(&original);
        let (decoded, _) = decode(&encoded).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn test_roundtrip_network_key() {
        let key = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08];
        let original = AntMessage::set_network_key(0, key);
        let encoded = encode(&original);
        let (decoded, _) = decode(&encoded).unwrap();
        assert_eq!(decoded, original);
    }

    // --- Checksum edge cases ---

    #[test]
    fn test_checksum_empty() {
        assert_eq!(calculate_checksum(&[]), 0);
    }

    #[test]
    fn test_checksum_single_byte() {
        assert_eq!(calculate_checksum(&[0x42]), 0x42);
    }

    #[test]
    fn test_decode_empty_input() {
        let result = decode(&[]);
        assert!(matches!(result, Err(AntError::InvalidMessage(_))));
    }

    #[test]
    fn test_roundtrip_enable_extended() {
        let original = AntMessage::enable_extended_messages(true);
        let (decoded, _) = decode(&encode(&original)).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn test_roundtrip_set_channel_period() {
        let original = AntMessage::set_channel_period(0, 8070);
        let (decoded, _) = decode(&encode(&original)).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn test_roundtrip_request_message() {
        let original = AntMessage::request_message(0, MessageId::Capabilities);
        let (decoded, _) = decode(&encode(&original)).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn test_encode_length_field() {
        // Verify length field matches actual data length for various sizes
        let msg1 = AntMessage::open_channel(0); // 1 byte data
        assert_eq!(encode(&msg1)[1], 1);

        let msg2 = AntMessage::assign_channel(0, 0, 0); // 3 bytes data
        assert_eq!(encode(&msg2)[1], 3);

        let key = [0; 8];
        let msg3 = AntMessage::set_network_key(0, key); // 9 bytes data
        assert_eq!(encode(&msg3)[1], 9);
    }
}
