#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::too_many_lines
)]
pub mod channel;
pub mod control;
pub mod data;
pub mod discovery;
pub mod error;
pub mod message;
pub mod rollover;
pub mod session;
pub mod usb;

pub use channel::{ANT_PLUS_RF_FREQUENCY, Channel, ChannelConfig, ChannelType};
pub use control::{FECapabilities, TrainingMode, UserConfiguration, page as control_page};
pub use data::{DeviceData, FitnessEquipmentData, HeartRateData, PowerData};
pub use discovery::{
    DeviceId, DeviceType, DiscoveredDevice, Discovery, DiscoveryConfig, DiscoveryEvent,
    Manufacturer, ProductInfo,
};
pub use error::{AntError, ResponseCode, Result};
pub use message::{AntMessage, MessageId};
pub use session::{PairedDevice, Session, SessionEvent};
pub use usb::{AntDevice, Capabilities};
