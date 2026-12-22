use std::ptr;

use spil_platform::{PlatformError, Volume};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{Error, HSTRING, Interface};

use crate::{mixer, process};

#[derive(Debug)]
pub(crate) struct CoreAudio;

impl Volume for CoreAudio {
    #[allow(unsafe_code)]
    fn volume(&self) -> Result<f32, PlatformError> {
        with_device(|endpoint: &IAudioEndpointVolume| {
            // SAFETY: with_device keeps COM and the endpoint live for this call.
            unsafe { endpoint.GetMasterVolumeLevelScalar() }.map_err(audio_error)
        })
    }

    #[allow(unsafe_code)]
    fn set_volume(&self, level: f32) -> Result<(), PlatformError> {
        mixer::level(level)?;
        with_device(|endpoint: &IAudioEndpointVolume| {
            // SAFETY: The scalar is validated and the event context is optional.
            unsafe { endpoint.SetMasterVolumeLevelScalar(level, ptr::null()) }.map_err(audio_error)
        })
    }

    #[allow(unsafe_code)]
    fn is_muted(&self) -> Result<bool, PlatformError> {
        with_device(|endpoint: &IAudioEndpointVolume| {
            // SAFETY: with_device keeps COM and the endpoint live for this call.
            Ok(unsafe { endpoint.GetMute() }
                .map_err(audio_error)?
                .as_bool())
        })
    }

    #[allow(unsafe_code)]
    fn set_muted(&self, muted: bool) -> Result<(), PlatformError> {
        with_device(|endpoint: &IAudioEndpointVolume| {
            // SAFETY: The endpoint is live and a null event context is allowed.
            unsafe { endpoint.SetMute(muted, ptr::null()) }.map_err(audio_error)
        })
    }

    fn supports_app_volume(&self) -> bool {
        true
    }

    #[allow(unsafe_code)]
    fn set_app_volume(&self, app: &str, level: f32) -> Result<(), PlatformError> {
        mixer::level(level)?;
        with_sessions(app, |volume| {
            // SAFETY: The scalar is validated and the event context is optional.
            unsafe { volume.SetMasterVolume(level, ptr::null()) }.map_err(audio_error)
        })
    }

    #[allow(unsafe_code)]
    fn set_app_muted(&self, app: &str, muted: bool) -> Result<(), PlatformError> {
        with_sessions(app, |volume| {
            // SAFETY: The session is live and a null event context is allowed.
            unsafe { volume.SetMute(muted, ptr::null()) }.map_err(audio_error)
        })
    }
}

fn audio_error(error: Error) -> PlatformError {
    PlatformError::Unavailable(format!("Core Audio: {error}"))
}

fn with_device<T: Interface, R>(
    perform: impl FnOnce(&T) -> Result<R, PlatformError>,
) -> Result<R, PlatformError> {
    with_endpoint(None, perform)
}

#[allow(unsafe_code)]
fn with_endpoint<T: Interface, R>(
    output: Option<&str>,
    perform: impl FnOnce(&T) -> Result<R, PlatformError>,
) -> Result<R, PlatformError> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: The guard is local to this thread and created only on
            // successful initialization (including S_FALSE).
            unsafe { CoUninitialize() };
        }
    }

    // SAFETY: The reserved pointer is null. A caller already in an STA owns
    // its COM lifetime; we must not balance RPC_E_CHANGED_MODE with uninit.
    let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _apartment = if status == RPC_E_CHANGED_MODE {
        None
    } else {
        status.ok().map_err(audio_error)?;
        Some(Apartment)
    };

    // SAFETY: COM is initialized on the calling thread. There is no aggregation
    // or activation data. All interface references drop before the guard.
    let interface = unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(audio_error)?;
        let device = match output {
            Some(id) => devices.GetDevice(&HSTRING::from(id)),
            None => devices.GetDefaultAudioEndpoint(eRender, eMultimedia),
        }
        .map_err(audio_error)?;
        device
            .Activate::<T>(CLSCTX_ALL, None)
            .map_err(audio_error)?
    };
    perform(&interface)
}

fn with_sessions(
    app: &str,
    update: impl Fn(&ISimpleAudioVolume) -> Result<(), PlatformError>,
) -> Result<(), PlatformError> {
    on_sessions(None, app, |volumes| volumes.iter().try_for_each(update))
}

#[allow(unsafe_code)]
fn on_sessions(
    output: Option<&str>,
    app: &str,
    perform: impl FnOnce(&[ISimpleAudioVolume]) -> Result<(), PlatformError>,
) -> Result<(), PlatformError> {
    let name = mixer::app_name(app)?;
    with_endpoint(output, |manager: &IAudioSessionManager2| {
        // SAFETY: The enumerator stays in the manager's apartment and indices
        // are bounded by its snapshot count.
        let sessions = unsafe { manager.GetSessionEnumerator() }.map_err(audio_error)?;
        let count = unsafe { sessions.GetCount() }.map_err(audio_error)?;
        let identified = (0..count).filter_map(|index| {
            // Protected processes and sessions that exited during enumeration
            // must not prevent controlling unrelated applications.
            let session = unsafe { sessions.GetSession(index) }.ok()?;
            Some((session_process(&session)?, session))
        });
        let mut volumes = Vec::new();
        mixer::update_sessions(&name, identified, |session| {
            volumes.push(session.cast::<ISimpleAudioVolume>().map_err(audio_error)?);
            Ok(())
        })?;
        perform(&volumes)
    })
}

impl spil_audio::Voice for CoreAudio {
    #[allow(unsafe_code)]
    fn duck(
        &self,
        output: &str,
        play: &mut dyn FnMut() -> Result<(), PlatformError>,
    ) -> Result<(), PlatformError> {
        let app = std::env::var("SPIL_VOICE_APP").map_err(|_| {
            PlatformError::Unavailable(
                "set SPIL_VOICE_APP to the local voice bridge executable".into(),
            )
        })?;
        // Scope changes to the bridge's playback session on CABLE Input.
        // Never change a capture endpoint or the default playback volume.
        on_sessions(Some(output), &app, |volumes| {
            let [volume] = volumes else {
                return Err(PlatformError::Unavailable(
                    "ambiguous voice bridge session".into(),
                ));
            };
            // SAFETY: on_sessions retains the COM apartment and session until
            // restoration. Scalars are normalized, event context is optional.
            unsafe {
                spil_audio::ducked(
                    || volume.GetMasterVolume().map_err(audio_error),
                    |level| {
                        volume
                            .SetMasterVolume(level, ptr::null())
                            .map_err(audio_error)
                    },
                    play,
                )
            }
        })
    }
}

#[allow(unsafe_code)]
fn session_process(session: &IAudioSessionControl) -> Option<String> {
    let control = session.cast::<IAudioSessionControl2>().ok()?;
    // SAFETY: The session is borrowed on its creating COM thread. Ignore
    // expired sessions to avoid matching a recycled process ID.
    if unsafe { control.GetState() }.ok()? == AudioSessionStateExpired {
        return None;
    }
    let pid = unsafe { control.GetProcessId() }.ok()?;
    if pid == 0 {
        return None;
    }
    process::name(pid).ok()
}
