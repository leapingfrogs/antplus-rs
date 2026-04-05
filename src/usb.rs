use std::thread;
use std::time::Duration;

use rusb::{DeviceHandle, GlobalContext};
use tokio::sync::mpsc;

use crate::error::{AntError, Result};
use crate::message::{self, AntMessage, MessageId};

/// Dynastream Innovations vendor ID
const ANT_VID: u16 = 0x0FCF;
/// ANT USB Stick 2 product ID
const ANT_PID: u16 = 0x1008;

/// USB read timeout
const USB_TIMEOUT: Duration = Duration::from_millis(100);

/// Low-level USB handle for ANT device
struct AntUsb {
    handle: DeviceHandle<GlobalContext>,
    interface: u8,
    endpoint_in: u8,
    endpoint_out: u8,
}

impl AntUsb {
    fn open() -> Result<Self> {
        let device = rusb::devices()?
            .iter()
            .find(|d| {
                d.device_descriptor()
                    .map(|desc| desc.vendor_id() == ANT_VID && desc.product_id() == ANT_PID)
                    .unwrap_or(false)
            })
            .ok_or(AntError::DeviceNotFound)?;

        let handle = device.open()?;

        // Find bulk endpoints from the first interface
        let config = device.active_config_descriptor()?;
        let interface = config
            .interfaces()
            .next()
            .ok_or_else(|| AntError::InvalidMessage("no USB interface found".into()))?;

        let interface_desc = interface
            .descriptors()
            .next()
            .ok_or_else(|| AntError::InvalidMessage("no interface descriptor".into()))?;

        let interface_num = interface_desc.interface_number();

        let mut endpoint_in = 0;
        let mut endpoint_out = 0;

        for endpoint in interface_desc.endpoint_descriptors() {
            if endpoint.transfer_type() == rusb::TransferType::Bulk {
                if endpoint.direction() == rusb::Direction::In {
                    endpoint_in = endpoint.address();
                } else {
                    endpoint_out = endpoint.address();
                }
            }
        }

        if endpoint_in == 0 || endpoint_out == 0 {
            return Err(AntError::InvalidMessage("bulk endpoints not found".into()));
        }

        // Try to detach kernel driver on Linux
        #[cfg(target_os = "linux")]
        {
            if handle.kernel_driver_active(interface_num)? {
                handle.detach_kernel_driver(interface_num)?;
            }
        }

        handle.claim_interface(interface_num)?;

        log::info!(
            "ANT USB device opened: interface={interface_num}, in=0x{endpoint_in:02x}, out=0x{endpoint_out:02x}"
        );

        Ok(Self {
            handle,
            interface: interface_num,
            endpoint_in,
            endpoint_out,
        })
    }

    fn read(&self, buf: &mut [u8]) -> Result<usize> {
        match self.handle.read_bulk(self.endpoint_in, buf, USB_TIMEOUT) {
            Ok(n) => Ok(n),
            Err(rusb::Error::Timeout) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }

    fn write(&self, data: &[u8]) -> Result<usize> {
        Ok(self
            .handle
            .write_bulk(self.endpoint_out, data, USB_TIMEOUT)?)
    }
}

impl Drop for AntUsb {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(self.interface);
        log::debug!("ANT USB device closed");
    }
}

/// High-level async ANT device
pub struct AntDevice {
    tx: mpsc::Sender<AntMessage>,
    rx: mpsc::Receiver<AntMessage>,
    shutdown: Option<mpsc::Sender<()>>,
}

impl AntDevice {
    /// Open the ANT USB device and spawn background I/O threads
    ///
    /// # Errors
    /// Returns an error if no ANT USB device is found or USB initialization fails.
    pub fn open() -> Result<Self> {
        let usb = AntUsb::open()?;

        // Channels for async communication
        let (device_tx, mut outgoing_rx) = mpsc::channel::<AntMessage>(32);
        let (incoming_tx, device_rx) = mpsc::channel::<AntMessage>(64);
        let (shutdown_tx, mut shutdown_rx) = mpsc::channel::<()>(1);

        // Spawn USB I/O thread
        thread::spawn(move || {
            let mut read_buf = [0u8; 64];
            let mut pending_data = Vec::new();

            loop {
                // Check for shutdown
                if shutdown_rx.try_recv().is_ok() {
                    log::debug!("USB I/O thread shutting down");
                    break;
                }

                // Handle outgoing messages
                while let Ok(msg) = outgoing_rx.try_recv() {
                    let encoded = message::encode(&msg);
                    if let Err(e) = usb.write(&encoded) {
                        log::error!("USB write error: {e}");
                        return;
                    }
                    log::trace!("TX: {msg:?}");
                }

                // Read incoming data
                match usb.read(&mut read_buf) {
                    Ok(0) => {}
                    Ok(n) => {
                        pending_data.extend_from_slice(&read_buf[..n]);

                        // Try to decode messages from pending data
                        while !pending_data.is_empty() {
                            match message::decode(&pending_data) {
                                Ok((msg, consumed)) => {
                                    log::trace!("RX: {msg:?}");
                                    pending_data.drain(..consumed);
                                    if incoming_tx.blocking_send(msg).is_err() {
                                        log::error!("Failed to send incoming message");
                                        return;
                                    }
                                }
                                Err(AntError::InvalidMessage(_)) => {
                                    // Need more data
                                    break;
                                }
                                Err(e) => {
                                    log::warn!("Decode error: {e}, dropping byte");
                                    pending_data.remove(0);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        log::error!("USB read error: {e}");
                        return;
                    }
                }

                // Small sleep to prevent busy-waiting
                thread::sleep(Duration::from_millis(1));
            }
        });

        Ok(Self {
            tx: device_tx,
            rx: device_rx,
            shutdown: Some(shutdown_tx),
        })
    }

    /// Send a message to the ANT device
    ///
    /// # Errors
    /// Returns an error if the send channel is closed.
    pub async fn send(&self, msg: AntMessage) -> Result<()> {
        self.tx.send(msg).await.map_err(|_| AntError::SendError)
    }

    /// Receive a message from the ANT device
    pub async fn recv(&mut self) -> Option<AntMessage> {
        self.rx.recv().await
    }

    /// Receive a message with timeout
    ///
    /// # Errors
    /// Returns an error if the timeout expires or the device is disconnected.
    pub async fn recv_timeout(&mut self, timeout: Duration) -> Result<AntMessage> {
        tokio::time::timeout(timeout, self.rx.recv())
            .await
            .map_err(|_| AntError::Timeout)?
            .ok_or(AntError::Disconnected)
    }

    /// Reset the ANT device and wait for startup message
    ///
    /// # Errors
    /// Returns an error if the reset command fails or the startup message is not received.
    pub async fn reset(&mut self) -> Result<()> {
        self.send(AntMessage::system_reset()).await?;

        // Wait for startup message
        let timeout = Duration::from_secs(2);
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            match self.recv_timeout(Duration::from_millis(100)).await {
                Ok(msg) if msg.msg_id == MessageId::StartupMessage => {
                    log::info!(
                        "ANT device reset complete, startup reason: 0x{:02x}",
                        msg.data.first().copied().unwrap_or(0)
                    );
                    return Ok(());
                }
                Ok(_) | Err(AntError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }

        Err(AntError::Timeout)
    }

    /// Request and return device capabilities
    ///
    /// # Errors
    /// Returns an error if the request fails or the response is invalid.
    pub async fn get_capabilities(&mut self) -> Result<Capabilities> {
        self.send(AntMessage::request_message(0, MessageId::Capabilities))
            .await?;

        let timeout = Duration::from_secs(1);
        let msg = self.recv_timeout(timeout).await?;

        if msg.msg_id != MessageId::Capabilities {
            return Err(AntError::InvalidMessage(format!(
                "expected Capabilities, got {:?}",
                msg.msg_id
            )));
        }

        if msg.data.len() < 4 {
            return Err(AntError::InvalidMessage(
                "capabilities data too short".into(),
            ));
        }

        Ok(Capabilities {
            max_channels: msg.data[0],
            max_networks: msg.data[1],
            standard_options: msg.data[2],
            advanced_options: msg.data[3],
        })
    }
}

impl Drop for AntDevice {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.try_send(());
        }
    }
}

/// ANT device capabilities
#[derive(Debug, Clone)]
pub struct Capabilities {
    pub max_channels: u8,
    pub max_networks: u8,
    pub standard_options: u8,
    pub advanced_options: u8,
}
