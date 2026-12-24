//! Starting this program's own processes, each in a job that ends it, and the
//! AppContainer profile and folder they need, which are taken away again.

use std::ffi::c_void;
use std::fs::File;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, LocalFree, SetHandleInformation,
    WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile};
use windows::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::Res;

/// The profile's name: this experiment's alone.
const PROFILE: PCWSTR = w!("VerbatimCrossingExperiment");

/// Deletes the profile; a profile that is not there is no error to anybody.
pub fn delete_profile() {
    // SAFETY: a constant name.
    let _ = unsafe { DeleteAppContainerProfile(PROFILE) };
}

/// The AppContainer, and the folder it may read: this program's copy and the
/// compiled guest. Both go when it is dropped.
pub struct Container {
    sid: PSID,
    pub folder: PathBuf,
}

impl Container {
    pub fn new(folder: PathBuf) -> Res<Self> {
        // What a run that was killed left behind.
        delete_profile();
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder)?;
        // SAFETY: constant names and no capabilities; the SID is freed on drop.
        let sid = unsafe { CreateAppContainerProfile(PROFILE, PROFILE, PROFILE, None) }?;
        // Made now, so that every error below still undoes it.
        let made = Self { sid, folder };
        let mut text = PWSTR::null();
        // SAFETY: the SID just made and a valid place for the text.
        unsafe { ConvertSidToStringSidW(sid, &raw mut text) }?;
        // SAFETY: the text the call just gave, ended by a zero.
        let name = unsafe { text.to_string() };
        // SAFETY: the text is the caller's to free, once, with LocalFree.
        let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        let mut grant = Command::new(r"C:\Windows\System32\icacls.exe")
            .arg(&made.folder)
            .args(["/grant", &format!("*{}:(OI)(CI)(RX)", name?), "/Q"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match grant.try_wait()? {
                Some(status) if status.success() => return Ok(made),
                Some(status) => return Err(format!("icacls ended with {status}").into()),
                None if Instant::now() > end => {
                    grant.kill()?;
                    return Err("icacls did not end in 10 seconds".into());
                }
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        delete_profile();
        // SAFETY: the SID CreateAppContainerProfile gave, freed once.
        unsafe { FreeSid(self.sid) };
        if let Err(error) = std::fs::remove_dir_all(&self.folder) {
            eprintln!("{} was not removed: {error}", self.folder.display());
        }
    }
}

/// A process and the job that ends it when this is dropped, or when this
/// program ends in any way.
pub struct Started {
    process: OwnedHandle,
    job: Option<OwnedHandle>,
}

impl Started {
    /// Waits for the process to end by itself: whether it did.
    pub fn ended(&self, limit: Duration) -> bool {
        let limit = u32::try_from(limit.as_millis()).unwrap_or(0);
        // SAFETY: an open process handle.
        unsafe { WaitForSingleObject(raw(&self.process), limit) == WAIT_OBJECT_0 }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // The job's one handle: closing it ends the process, waited for so
        // that its file can be removed.
        self.job = None;
        self.ended(Duration::from_secs(5));
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn job() -> Res<OwnedHandle> {
    // SAFETY: a new job with no name; the handle is owned at once.
    let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null())?.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the structure its class names, with its size.
    unsafe {
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    }?;
    Ok(job)
}

/// Starts `exe` with `arguments`, inheriting exactly `inherit` and `log`, in a
/// job from its first moment, in `container` if one is given, with no console.
pub fn start(
    exe: &Path,
    arguments: &str,
    inherit: &[&OwnedHandle],
    log: &File,
    container: Option<&Container>,
) -> Res<Started> {
    let job = job()?;
    let jobs = [raw(&job)];
    let log = HANDLE(log.as_raw_handle());
    let mut handles: Vec<HANDLE> = inherit.iter().map(|handle| raw(handle)).collect();
    handles.push(log);
    for &handle in &handles {
        // SAFETY: open handles of this process's. Nothing else here starts a
        // process while they are inheritable.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }?;
    }
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: container.map_or(PSID(std::ptr::null_mut()), |container| container.sid),
        ..Default::default()
    };
    let mut given: Vec<(u32, *const c_void, usize)> = vec![
        (
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            handles.as_ptr().cast(),
            size_of_val(handles.as_slice()),
        ),
        (PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_ptr().cast(), size_of_val(&jobs)),
    ];
    if container.is_some() {
        given.push((
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            (&raw const capabilities).cast(),
            size_of_val(&capabilities),
        ));
    }
    let count = given.len() as u32;
    let mut size = 0;
    // SAFETY: the first call only gives the size, failing as it does.
    let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &raw mut size) };
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: the buffer is of the size asked for and outlives the list.
    unsafe { InitializeProcThreadAttributeList(Some(list), count, None, &raw mut size) }?;
    let mut line: Vec<u16> = format!("\"{}\" {arguments}", exe.display())
        .encode_utf16()
        .chain([0])
        .collect();
    let exe_name = HSTRING::from(exe);
    let folder = HSTRING::from(exe.parent().unwrap_or(exe));
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdOutput = log;
    startup.StartupInfo.hStdError = log;
    startup.lpAttributeList = list;
    let mut made = PROCESS_INFORMATION::default();
    let result = given
        .iter()
        .try_for_each(|&(attribute, value, size)| {
            // SAFETY: each value outlives the process's creation below.
            unsafe {
                UpdateProcThreadAttribute(list, 0, attribute as usize, Some(value), size, None, None)
            }
        })
        .and_then(|()| {
            // SAFETY: every pointer is to a local alive across the call, and the
            // startup's size says it is the extended one its flag names.
            unsafe {
                CreateProcessW(
                    &exe_name,
                    Some(PWSTR(line.as_mut_ptr())),
                    None,
                    None,
                    true,
                    EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS,
                    None,
                    &folder,
                    (&raw const startup).cast(),
                    &raw mut made,
                )
            }
        });
    // SAFETY: the list initialized above, deleted once.
    unsafe { DeleteProcThreadAttributeList(list) };
    result?;
    // SAFETY: the new thread's handle, closed once, and the process's, owned.
    let process = unsafe {
        CloseHandle(made.hThread)?;
        OwnedHandle::from_raw_handle(made.hProcess.0)
    };
    Ok(Started { process, job: Some(job) })
}
