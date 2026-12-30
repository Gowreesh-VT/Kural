//! One stream of sound from a device or an app, as 16 kHz with one channel.

use std::mem::ManuallyDrop;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, E_FAIL, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVE_FORMAT_PCM, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Error, IUnknown, Interface, Ref, Result, implement};

use super::devices;

/// Windows keeps this much sound for us, in units of 100 ns.
const ONE_SECOND: i64 = 10_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A microphone, by its id.
    Microphone(String),
    /// Everything played by this device. The only way before Windows 11.
    Speakers(String),
    /// This process and all it started.
    App(u32),
    /// Everything except this process and all it started.
    AllBut(u32),
}

/// Windows doesn't let Kural use it.
pub fn is_refused(error: &Error) -> bool {
    error.code() == E_ACCESSDENIED
}

pub struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    ready: Event,
}

/// Windows signals this when there is sound.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // Safety: made in `Stream::open`, and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Stream {
    pub fn open(target: &Target) -> Result<Self> {
        let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if !matches!(target, Target::Microphone(_)) {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: 16_000,
            nAvgBytesPerSec: 32_000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // Safety: `format` lives through the call, and the event as long as the stream.
        unsafe {
            let client: IAudioClient = match target {
                Target::Microphone(id) | Target::Speakers(id) => {
                    devices::by_id(id)?.Activate(CLSCTX_ALL, None)?
                }
                Target::App(process) => process_client(*process, true)?,
                Target::AllBut(process) => process_client(*process, false)?,
            };
            let share = AUDCLNT_SHAREMODE_SHARED;
            client.Initialize(share, flags, ONE_SECOND, 0, &format, None)?;
            let ready = Event(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(ready.0)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                ready,
            })
        }
    }

    /// Waits up to 100 ms, then hands over everything there is, with the time at which each packet
    /// began, if Windows knows it.
    pub fn read(&self, mut give: impl FnMut(&[i16], Option<f64>)) -> Result<()> {
        // Safety: a packet's sound is only used before it is given back.
        unsafe {
            WaitForSingleObject(self.ready.0, 100);
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                let mut time = 0;
                self.capture
                    .GetBuffer(&mut data, &mut count, &mut flags, None, Some(&mut time))?;
                let is = |flag: i32| flags & flag as u32 != 0;
                let bad_time = is(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0) || time == 0;
                let start_ms = (!bad_time).then_some(time as f64 / 10_000.0);
                let count_here = count as usize;
                if is(AUDCLNT_BUFFERFLAGS_SILENT.0) || data.is_null() {
                    give(&vec![0; count_here], start_ms);
                } else {
                    give(
                        std::slice::from_raw_parts(data.cast::<i16>(), count_here),
                        start_ms,
                    );
                }
                self.capture.ReleaseBuffer(count)?;
            }
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Safety: a stopped stream may be stopped again.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Tells us when Windows has made the stream.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Made(SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Made_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

/// Records what one process and all it started play, or everything else.
fn process_client(process: u32, only: bool) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: if only {
                    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                } else {
                    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                },
            },
        },
    };
    // Windows would free the blob with this, but `params` isn't its to free.
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of_val(&params) as u32,
                        pBlobData: (&raw mut params).cast(),
                    },
                },
            }),
        },
    });
    let (send, made) = sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Made(send).into();
    // Safety: `params` and `variant` live until the end of this function. If Windows never
    // answers, it has already copied them.
    unsafe {
        let device = VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK;
        let work =
            ActivateAudioInterfaceAsync(device, &IAudioClient::IID, Some(&*variant), &handler)?;
        let waited = made.recv_timeout(Duration::from_secs(5));
        waited.map_err(|_| Error::from_hresult(E_FAIL))?;
        let (mut result, mut client): (_, Option<IUnknown>) = (E_FAIL, None);
        work.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client.ok_or(Error::from_hresult(E_FAIL))?.cast()
    }
}
