//! The microphone, through cpal: the system's default input or a named one.

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{
    Device, DeviceId, ErrorKind, FromSample, I24, InputCallbackInfo, SampleFormat, SizedSample,
    Stream, StreamConfig, U24,
};
use serde::Serialize;

use super::capture::{CaptureError, Format, Producer, Source};

/// An input device, as `devices list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    /// The name the system gives it.
    pub name: String,
    /// The host and the device: `--device` accepts it as well as the name.
    pub id: String,
    /// Whether it is the system's default input.
    pub default: bool,
    /// The rate it records at by default; `null` when it does not say.
    pub sample_rate: Option<u32>,
    /// The channels it records by default; `null` when it does not say.
    pub channels: Option<u16>,
}

/// The input devices of the default audio host.
pub fn list() -> Result<Vec<DeviceInfo>, CaptureError> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let devices = host.input_devices().map_err(from_cpal)?;
    Ok(devices
        .map(|device| {
            let (name, id) = identify(&device);
            let config = device.default_input_config().ok();
            DeviceInfo {
                name,
                default: device
                    .id()
                    .ok()
                    .is_some_and(|i| Some(&i) == default.as_ref()),
                id,
                sample_rate: config
                    .as_ref()
                    .map(cpal::SupportedStreamConfig::sample_rate),
                channels: config.as_ref().map(cpal::SupportedStreamConfig::channels),
            }
        })
        .collect())
}

/// The device's name and id, as text.
fn identify(device: &Device) -> (String, String) {
    let name = device
        .description()
        .map_or_else(|_| "unnamed device".to_string(), |d| d.name().to_string());
    let id = device
        .id()
        .as_ref()
        .map_or_else(|_| String::new(), DeviceId::to_string);
    (name, id)
}

/// Which of `devices`, given as (name, id), `wanted` names: its id, or else
/// its name, ignoring case. The first one when several share the name.
fn find(devices: &[(String, String)], wanted: &str) -> Option<usize> {
    devices.iter().position(|(_, id)| id == wanted).or_else(|| {
        devices
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case(wanted))
    })
}

/// An open input device, recording once started. Dropping it stops the
/// stream and closes the device.
pub struct Microphone {
    device: Device,
    name: String,
    config: StreamConfig,
    sample_format: SampleFormat,
    stream: Option<Stream>,
}

impl Microphone {
    /// Opens the default input, or the one `wanted` names, in the format the
    /// device records by default.
    pub fn open(wanted: Option<&str>) -> Result<Self, CaptureError> {
        let host = cpal::default_host();
        let device = match wanted {
            None => host.default_input_device().ok_or(CaptureError::NoDevice)?,
            Some(wanted) => {
                let mut devices: Vec<Device> = host.input_devices().map_err(from_cpal)?.collect();
                let named: Vec<_> = devices.iter().map(identify).collect();
                let index = find(&named, wanted)
                    .ok_or_else(|| CaptureError::DeviceNotFound(wanted.to_string()))?;
                devices.swap_remove(index)
            }
        };
        let supported = device.default_input_config().map_err(from_cpal)?;
        Ok(Self {
            name: identify(&device).0,
            config: supported.config(),
            sample_format: supported.sample_format(),
            device,
            stream: None,
        })
    }

    /// A stream of `T` samples, each converted to `f32` in the callback.
    fn build<T>(&self, mut producer: Producer) -> Result<Stream, CaptureError>
    where
        T: SizedSample + Send + 'static,
        f32: FromSample<T>,
    {
        let errors = producer.errors();
        self.device
            .build_input_stream(
                self.config,
                move |data: &[T], _: &InputCallbackInfo| {
                    producer.push(data.iter().map(|&s| f32::from_sample_(s)));
                },
                move |error| {
                    if let Some(error) = fatal(error) {
                        errors.report(error);
                    }
                },
                None,
            )
            .map_err(from_cpal)
    }
}

impl Source for Microphone {
    fn format(&self) -> Format {
        Format {
            sample_rate: self.config.sample_rate,
            channels: self.config.channels,
        }
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn start(&mut self, producer: Producer) -> Result<(), CaptureError> {
        let stream = match self.sample_format {
            SampleFormat::I8 => self.build::<i8>(producer),
            SampleFormat::I16 => self.build::<i16>(producer),
            SampleFormat::I24 => self.build::<I24>(producer),
            SampleFormat::I32 => self.build::<i32>(producer),
            SampleFormat::I64 => self.build::<i64>(producer),
            SampleFormat::U8 => self.build::<u8>(producer),
            SampleFormat::U16 => self.build::<u16>(producer),
            SampleFormat::U24 => self.build::<U24>(producer),
            SampleFormat::U32 => self.build::<u32>(producer),
            SampleFormat::U64 => self.build::<u64>(producer),
            SampleFormat::F32 => self.build::<f32>(producer),
            SampleFormat::F64 => self.build::<f64>(producer),
            other => Err(CaptureError::Unsupported(format!("{other} samples"))),
        }?;
        stream.play().map_err(from_cpal)?;
        self.stream = Some(stream);
        Ok(())
    }
}

/// What a cpal error means for the recording.
fn from_cpal(error: cpal::Error) -> CaptureError {
    let message = error.to_string();
    match error.kind() {
        ErrorKind::PermissionDenied => CaptureError::Denied(message),
        ErrorKind::DeviceBusy => CaptureError::Busy(message),
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
            CaptureError::DeviceLost(message)
        }
        ErrorKind::UnsupportedConfig | ErrorKind::UnsupportedOperation => {
            CaptureError::Unsupported(message)
        }
        _ => CaptureError::Backend(message),
    }
}

/// The stream errors that end a recording. It goes on after a reroute to the
/// new default input, a refused real-time priority, and an overrun: a busy
/// machine dropped a moment of audio. macOS also says so when it skips the
/// first hundredth of a second, as it did in 6 of 19 recordings on a MacBook.
fn fatal(error: cpal::Error) -> Option<CaptureError> {
    match error.kind() {
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => None,
        _ => Some(from_cpal(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(devices: &[(&str, &str)]) -> Vec<(String, String)> {
        devices
            .iter()
            .map(|(name, id)| ((*name).to_string(), (*id).to_string()))
            .collect()
    }

    #[test]
    fn test_a_device_is_found_by_id_or_by_name() {
        let devices = named(&[
            ("USB Microphone", "alsa:hw:1,0"),
            ("Built-in Audio", "alsa:hw:0,0"),
            ("usb microphone", "alsa:hw:2,0"),
        ]);
        assert_eq!(find(&devices, "alsa:hw:0,0"), Some(1));
        assert_eq!(find(&devices, "built-in audio"), Some(1));
        assert_eq!(find(&devices, "USB MICROPHONE"), Some(0));
        assert_eq!(find(&devices, "alsa:hw:2,0"), Some(2));
        assert_eq!(find(&devices, "Built-in"), None);
        assert_eq!(find(&[], "anything"), None);
    }

    #[test]
    fn test_cpal_errors_map_to_capture_errors() {
        let cases = [
            (ErrorKind::PermissionDenied, "Denied"),
            (ErrorKind::DeviceBusy, "Busy"),
            (ErrorKind::DeviceNotAvailable, "DeviceLost"),
            (ErrorKind::StreamInvalidated, "DeviceLost"),
            (ErrorKind::UnsupportedConfig, "Unsupported"),
            (ErrorKind::HostUnavailable, "Backend"),
            (ErrorKind::Other, "Backend"),
        ];
        for (kind, expected) in cases {
            let error = from_cpal(cpal::Error::with_message(kind, "detail"));
            assert!(
                format!("{error:?}").starts_with(expected),
                "{kind:?}: {error:?}"
            );
        }
    }

    #[test]
    fn test_the_message_reaches_the_user() {
        let error = from_cpal(cpal::Error::with_message(
            ErrorKind::DeviceBusy,
            "held by another app",
        ));
        assert!(error.to_string().contains("held by another app"), "{error}");
    }

    #[test]
    fn test_what_the_stream_survives_does_not_end_the_recording() {
        for kind in [
            ErrorKind::DeviceChanged,
            ErrorKind::RealtimeDenied,
            ErrorKind::Xrun,
        ] {
            assert!(fatal(cpal::Error::new(kind)).is_none(), "{kind:?}");
        }
        assert!(matches!(
            fatal(cpal::Error::new(ErrorKind::DeviceNotAvailable)),
            Some(CaptureError::DeviceLost(_))
        ));
    }
}
