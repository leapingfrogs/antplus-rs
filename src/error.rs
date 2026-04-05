use thiserror::Error;

#[derive(Debug, Error)]
pub enum AntError {
    #[error("ANT USB device not found")]
    DeviceNotFound,

    #[error("USB error: {0}")]
    Usb(#[from] rusb::Error),

    #[error("Invalid message: {0}")]
    InvalidMessage(String),

    #[error("Checksum mismatch")]
    ChecksumError,

    #[error("Channel error: {0:02x}")]
    ChannelError(u8),

    #[error("Timeout waiting for response")]
    Timeout,

    #[error("Device disconnected")]
    Disconnected,

    #[error("Send failed: channel closed")]
    SendError,
}

pub type Result<T> = std::result::Result<T, AntError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ResponseCode {
    NoError = 0x00,
    RxSearchTimeout = 0x01,
    RxFail = 0x02,
    TxComplete = 0x03,
    TransferRxFailed = 0x04,
    TransferTxCompleted = 0x05,
    TransferTxFailed = 0x06,
    ChannelClosed = 0x07,
    RxFailGoToSearch = 0x08,
    ChannelCollision = 0x09,
    TransferTxStart = 0x0A,
    // Error codes
    ChannelInWrongState = 0x15,
    ChannelNotOpened = 0x16,
    ChannelIdNotSet = 0x18,
    CloseAllChannels = 0x19,
    TransferInProgress = 0x1F,
    TransferSequenceNumberError = 0x20,
    TransferInError = 0x21,
    MessageSizeExceedsLimit = 0x27,
    InvalidMessage = 0x28,
    InvalidNetworkNumber = 0x29,
    InvalidListId = 0x30,
    InvalidScanTxChannel = 0x31,
    InvalidParameterProvided = 0x33,
    EventQueueOverflow = 0x35,
    UsbStringWriteFail = 0x70,
    MesgSerialErrorId = 0xAE,
}

impl ResponseCode {
    #[must_use]
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0x00 => Some(Self::NoError),
            0x01 => Some(Self::RxSearchTimeout),
            0x02 => Some(Self::RxFail),
            0x03 => Some(Self::TxComplete),
            0x04 => Some(Self::TransferRxFailed),
            0x05 => Some(Self::TransferTxCompleted),
            0x06 => Some(Self::TransferTxFailed),
            0x07 => Some(Self::ChannelClosed),
            0x08 => Some(Self::RxFailGoToSearch),
            0x09 => Some(Self::ChannelCollision),
            0x0A => Some(Self::TransferTxStart),
            0x15 => Some(Self::ChannelInWrongState),
            0x16 => Some(Self::ChannelNotOpened),
            0x18 => Some(Self::ChannelIdNotSet),
            0x19 => Some(Self::CloseAllChannels),
            0x1F => Some(Self::TransferInProgress),
            0x20 => Some(Self::TransferSequenceNumberError),
            0x21 => Some(Self::TransferInError),
            0x27 => Some(Self::MessageSizeExceedsLimit),
            0x28 => Some(Self::InvalidMessage),
            0x29 => Some(Self::InvalidNetworkNumber),
            0x30 => Some(Self::InvalidListId),
            0x31 => Some(Self::InvalidScanTxChannel),
            0x33 => Some(Self::InvalidParameterProvided),
            0x35 => Some(Self::EventQueueOverflow),
            0x70 => Some(Self::UsbStringWriteFail),
            0xAE => Some(Self::MesgSerialErrorId),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_error(&self) -> bool {
        (*self as u8) >= 0x15
    }
}
