# antplus-rs

[![Crates.io](https://img.shields.io/crates/v/antplus-rs.svg)](https://crates.io/crates/antplus-rs)
[![Docs.rs](https://docs.rs/antplus-rs/badge.svg)](https://docs.rs/antplus-rs)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A pure-Rust ANT+ USB protocol stack for fitness sensors and trainers.

`antplus-rs` gives you a complete path from plugging in an ANT+ USB stick
(Garmin, Suunto, generic Nordic-based sticks) to receiving structured data
from power meters, heart-rate monitors, and smart trainers — and sending
control commands back to FE-C controllable trainers (ERG mode, simulation
mode with grade and wind).

```toml
[dependencies]
antplus-rs = "0.1"
```

```rust
use antplus::{Discovery, DiscoveryConfig};
```

## Before you start: the ANT+ network key

ANT+ devices only communicate on a network identified by an 8-byte
*network key*. That key is distributed by the
[ANT+ Alliance](https://www.thisisant.com/) to registered *Adopters*. Becoming
an Adopter is free, but the licence agreement forbids redistribution of the
key — which is why **this crate does not ship it**. You must obtain your own
copy and supply it to `DiscoveryConfig`:

1. Sign up as an ANT+ Adopter at <https://www.thisisant.com/my-ant/join-adopter>
   (free).
2. Find the network key in the Adopter licensing materials.
3. Store it somewhere your application can read it — an environment variable,
   a local config file, or a private constant in your own source tree. Do
   **not** commit the literal value to a public repository.
4. Pass the 8-byte array to [`DiscoveryConfig::new`] when you configure
   discovery.

```rust
// Read the key from an environment variable at startup, for example.
// (Format it however you like — this crate only cares about the 8 raw bytes.)
let network_key: [u8; 8] = load_network_key_from_env();
let config = DiscoveryConfig::new(network_key);
```

There is intentionally no `Default` impl on `DiscoveryConfig`: a silent
default would either ship a placeholder that fails at runtime or redistribute
the licensed value. Making the key a required argument forces every caller
to think about where it comes from.

## Features

- **USB I/O** over [`rusb`](https://crates.io/crates/rusb) with vendored
  libusb, so it builds cleanly on Linux, macOS and Windows without a system
  libusb install.
- **Device discovery** across multiple channels with per-device-type timeouts,
  reporting a stream of `DiscoveryEvent`s as devices appear, update, or a
  search ends.
- **Paired sessions** that hand out `SessionEvent`s carrying fully parsed
  device data — you never touch raw ANT message bytes unless you want to.
- **Data parsers** for:
  - Power meters (device type 11): instantaneous power, cadence, accumulated
    power with wraparound-safe averaging.
  - Fitness equipment / smart trainers (device type 17, FE-C): power, speed,
    cadence, heart rate, distance, elapsed time, torque pages with rollover
    handling.
  - Heart-rate monitors (device type 120): instantaneous HR, R-R intervals.
- **Trainer control** via FE-C pages: basic resistance, ERG (target power),
  and simulation mode (grade + wind + user configuration). Both blocking and
  queued variants are exposed.
- **Common pages** (manufacturer ID, product info) are parsed during
  discovery so you can show real device names, not just ANT device IDs.
- **Rollover helpers** for the wrapping counters every ANT+ profile uses,
  factored out so you can reuse them for custom profiles.
- **Low-level access** if you want it: raw `AntMessage` codec, channel
  management, and direct `AntDevice` USB I/O are all public.

## Quick start — read power meter data

```rust
use antplus::{Discovery, DiscoveryConfig, DiscoveryEvent, Session, SessionEvent, DeviceData};
use std::time::Duration;

#[tokio::main]
async fn main() -> antplus::Result<()> {
    // Open the first ANT+ USB stick we can find and reset it.
    let mut device = antplus::AntDevice::open()?;
    device.reset()?;

    // Load your ANT+ network key (see the "Before you start" section above).
    let network_key: [u8; 8] = load_network_key();

    // Search for ~10 seconds for any power meter on the air.
    let config = DiscoveryConfig {
        search_timeout: 12, // ~10 seconds at the ANT+ default
        ..DiscoveryConfig::new(network_key)
    };
    let mut discovery = Discovery::new(device, config);
    discovery.start()?;

    let mut session: Option<Session> = None;

    loop {
        for event in discovery.poll()? {
            match event {
                DiscoveryEvent::DeviceFound(dev) => {
                    println!("Found {:?} id={}", dev.device_type, dev.device_id);
                    session = Some(Session::from_discovery(discovery, &dev)?);
                    break;
                }
                DiscoveryEvent::SearchTimeout => return Ok(()),
                _ => {}
            }
        }
        if session.is_some() { break; }
    }

    // Paired. Stream live data.
    let mut session = session.unwrap();
    loop {
        for event in session.poll()? {
            if let SessionEvent::Data { data: DeviceData::Power(p), .. } = event {
                println!("{}W @ {:?}rpm", p.instantaneous_power, p.cadence);
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
```

## Control a smart trainer (ERG and simulation)

```rust
use antplus::{Session, TrainingMode, UserConfiguration};

async fn set_erg(session: &mut Session, fe_id: &antplus::DeviceId) -> antplus::Result<()> {
    // ERG mode: trainer holds 200 W regardless of cadence.
    session.queue_training_mode(
        fe_id,
        &TrainingMode::TargetPower { power_watts: 200 },
        &UserConfiguration::default(),
    )?;
    Ok(())
}

async fn simulate_climb(session: &mut Session, fe_id: &antplus::DeviceId) -> antplus::Result<()> {
    // Simulation mode: 5% grade, no wind, rider 80 kg on a 9 kg bike.
    let config = UserConfiguration {
        user_weight_kg: 80.0,
        bike_weight_kg: 9.0,
        ..UserConfiguration::default()
    };
    session.queue_training_mode(
        fe_id,
        &TrainingMode::Simulation { grade_percent: 5.0, wind_speed_kmh: 0 },
        &config,
    )?;
    Ok(())
}
```

## Architecture

```
AntDevice (usb.rs)                 raw USB bulk I/O over rusb
    │
    ├── Channel (channel.rs)       ANT channel assignment and open/close
    │
    ├── Discovery (discovery.rs)   scan-for-devices, common-page parsing
    │       │
    │       ▼  Session::from_discovery()
    │
    ├── Session (session.rs)       paired connection, event pump, control queue
    │       │
    │       ├── data.rs            parse device pages → DeviceData
    │       ├── control.rs         build FE-C control pages
    │       └── rollover.rs        wraparound-safe delta / average helpers
    │
    └── message.rs                 ANT message codec (SYNC, checksum, …)
```

Every layer is public — most apps will only need `Discovery`, `Session`, and
the data types, but you can drop down to raw `AntMessage`s if you're
implementing a profile this crate doesn't cover yet.

## Supported profiles

| Profile                | Device type | Status                          |
| ---------------------- | ----------- | ------------------------------- |
| Power meter            | 11          | ✓ parse standard pages          |
| Fitness equipment/FE-C | 17          | ✓ parse + control (ERG/sim)     |
| Heart rate             | 120         | ✓ parse HR + R-R intervals      |

Contributions for other ANT+ profiles (speed+cadence, running dynamics,
muscle oxygen, etc.) are very welcome — the parser + rollover scaffolding
makes them straightforward to add.

## Platform support

| OS          | Status | Notes                                                   |
| ----------- | ------ | ------------------------------------------------------- |
| Linux       | ✓      | Needs a udev rule for user access to the USB stick.     |
| macOS       | ✓      | Works with system libusb via the vendored build.        |
| Windows     | ✓      | Needs a WinUSB driver bound via Zadig.                  |

Example Linux udev rule for common Garmin sticks:

```
SUBSYSTEM=="usb", ATTRS{idVendor}=="0fcf", ATTRS{idProduct}=="1008", MODE="0666"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0fcf", ATTRS{idProduct}=="1009", MODE="0666"
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT License ([LICENSE-MIT](LICENSE-MIT) or
  <http://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
