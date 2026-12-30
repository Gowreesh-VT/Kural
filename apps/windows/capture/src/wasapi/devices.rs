//! Microphones, speakers, and the programs that use them.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor, eCapture, eCommunications, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantToStringAlloc, PropVariantToUInt32,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::core::{Interface, PCWSTR, PWSTR, Result};

use crate::apps::{Process, Sound};
use crate::{Microphone, Output, outputs};

fn all() -> Result<IMMDeviceEnumerator> {
    // Safety: an ordinary object of Windows. The thread is ready for it (see `Com`).
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Takes over a text that Windows made.
fn text(from: PWSTR) -> String {
    // Safety: every caller passes a text that Windows just made for us to free.
    unsafe {
        let text = from.to_string().unwrap_or_default();
        CoTaskMemFree(Some(from.as_ptr().cast()));
        text
    }
}

pub fn by_id(id: &str) -> Result<IMMDevice> {
    let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
    // Safety: `id` ends with 0 and lives through the call.
    unsafe { all()?.GetDevice(PCWSTR(id.as_ptr())) }
}

fn usual(flow: EDataFlow, role: ERole) -> Result<IMMDevice> {
    // Safety: an ordinary call.
    unsafe { all()?.GetDefaultAudioEndpoint(flow, role) }
}

fn active(flow: EDataFlow) -> Result<Vec<IMMDevice>> {
    // Safety: ordinary calls.
    unsafe {
        let list = all()?.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        (0..list.GetCount()?).map(|i| list.Item(i)).collect()
    }
}

fn id(device: &IMMDevice) -> Result<String> {
    // Safety: the text is ours to free.
    Ok(text(unsafe { device.GetId()? }))
}

fn property(device: &IMMDevice, key: &PROPERTYKEY) -> Result<PROPVARIANT> {
    // Safety: ordinary calls.
    unsafe { device.OpenPropertyStore(STGM_READ)?.GetValue(key) }
}

fn name(device: &IMMDevice) -> Result<String> {
    let value = property(device, &PKEY_Device_FriendlyName)?;
    // Safety: the text is ours to free.
    Ok(text(unsafe { PropVariantToStringAlloc(&value)? }))
}

pub fn microphones() -> Result<Vec<Microphone>> {
    let list = active(eCapture)?;
    let one = |device| {
        Ok(Microphone {
            id: id(device)?,
            name: name(device)?,
        })
    };
    Ok(list
        .iter()
        .filter_map(|device| Result::ok(one(device)))
        .collect())
}

/// The chosen microphone if it is connected, or the one Windows uses for calls.
pub fn microphone(chosen: Option<&str>) -> Option<String> {
    let connected = || {
        active(eCapture)
            .ok()?
            .iter()
            .find_map(|d| id(d).ok().filter(|x| Some(x.as_str()) == chosen))
    };
    chosen
        .and_then(|_| connected())
        .or_else(|| id(&usual(eCapture, eCommunications).ok()?).ok())
}

pub fn speakers() -> Option<String> {
    id(&usual(eRender, eConsole).ok()?).ok()
}

pub fn output() -> Output {
    let read = || -> Result<Output> {
        let device = usual(eRender, eConsole)?;
        let shape = property(&device, &PKEY_AudioEndpoint_FormFactor)?;
        // Safety: only reads the value.
        let shape = unsafe { PropVariantToUInt32(&shape)? };
        Ok(outputs::classify(shape, &name(&device)?))
    };
    read().unwrap_or(Output::Unknown)
}

/// Every process that is using a microphone or speakers now.
pub fn sounds() -> Result<Vec<Sound>> {
    let mut sounds = vec![];
    for (flow, mic) in [(eCapture, true), (eRender, false)] {
        for device in active(flow)? {
            // One device that doesn't answer mustn't hide the others.
            let _ = sessions(&device, |process| {
                sounds.push(Sound {
                    process,
                    mic,
                    plays: !mic,
                });
            });
        }
    }
    Ok(sounds)
}

fn sessions(device: &IMMDevice, mut each: impl FnMut(u32)) -> Result<()> {
    // Safety: ordinary calls.
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let session: IAudioSessionControl2 = list.GetSession(i)?.cast()?;
            let active = session.GetState()? == AudioSessionStateActive;
            if active && session.IsSystemSoundsSession() != S_OK {
                each(session.GetProcessId()?);
            }
        }
    }
    Ok(())
}

pub fn processes() -> Vec<Process> {
    let mut found = vec![];
    // Safety: `entry` says its own size, and the list is closed at the end.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more {
            let name = entry.szExeFile;
            let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            found.push(Process {
                id: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                program: String::from_utf16_lossy(&name[..end]).to_lowercase(),
            });
            more = Process32NextW(list, &mut entry).is_ok();
        }
        let _ = CloseHandle(list);
    }
    found
}
